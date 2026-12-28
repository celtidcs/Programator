Programator — Guía de puesta en marcha

Esta carpeta contiene todo lo necesario para ejecutar Programator. La aplicación es totalmente portable y no requiere instalador: basta con copiar el directorio completo en la ubicación deseada del sistema y ejecutarlo desde allí.


Contenido de la carpeta

El fichero programator.exe es el ejecutable del arnés; en el paquete de Linux se llama programator, sin extensión. Es el único binario que se inicia directamente.

El fichero programator.ejemplo.toml es una plantilla comentada con todas las opciones disponibles y sus valores por defecto.

El fichero programator.toml es el archivo local de configuración, con las rutas y parámetros propios de tu equipo. No viene en el paquete: lo crea el script preparar-portable a partir de programator.ejemplo.toml si todavía no existe, y si ya existe no lo toca. También puedes crearlo tú copiando el ejemplo.

Los scripts preparar-portable.ps1, en el paquete de Windows, y preparar-portable.sh, en el de Linux, descargan el motor y el modelo, como se explica más abajo.

El fichero motor/compatibles.toml es la lista de compilaciones de llama.cpp comprobadas con Programator: de ella sacan los scripts qué compilación instalar, con el nombre, la huella y el tamaño de cada paquete, y Programator lleva dentro la misma lista, con la que sabe qué modelos reconoce tu motor.

El fichero programator.ico es el icono distintivo de la aplicación. Solo viene en el paquete de Windows.

El fichero ultima-carpeta.txt es un registro automático con la última carpeta de trabajo utilizada, generado por el propio arnés. No viene en el paquete: aparece tras la primera ejecución.

Los ficheros INSTALACION.md y DEFECTOS-CONOCIDOS.md son la guía de instalación paso a paso y la lista de defectos conocidos. Las comprobaciones que requieren hardware real y no pueden automatizarse en la suite de pruebas no vienen en el paquete: están en el repositorio, en el documento docs/pruebas-manuales.md.

El fichero LICENSE es la licencia de Programator.

La carpeta plantillas/ contiene los documentos y guías que el arnés instala o publica dinámicamente en el proyecto donde trabaje.

La carpeta banco/ trae los encargos del banco de modelos, en banco/encargos/, y su configuración, banco/banco.toml, para medir un modelo en esta máquina.

La carpeta vigilante/ trae gestor-vigilante (gestor-vigilante.exe en Windows), el vigilante del canal de Gestor Agentes, con su licencia en Licencia.txt y su propio LEEME.txt. Es un programa de terceros, con licencia GPL-3.0-or-later. Programator lo copia al proyecto en el que trabaja si allí no hay ninguno, como se cuenta más abajo.

La carpeta herramientas/ es el directorio donde reside el motor, llama-server.exe en Windows y llama-server en Linux, junto a sus bibliotecas de enlace dinámico.

La carpeta modelos/ es el directorio destinado a alojar los modelos cuantizados en formato GGUF. Un modelo que se publica partido en varios ficheros va con todos ellos juntos, con el nombre que traen.

Las carpetas herramientas/ y modelos/ no se distribuyen con el repositorio debido a su gran volumen: el motor pesa algo más de un giga y el modelo trece. Si tu copia no las incluye, hay dos formas de conseguirlas.

La corta. Lanza el script que viene en esta misma carpeta y se ocupa de todo. En Windows la orden es la primera de estas dos, y en Linux la segunda:

    powershell -ExecutionPolicy Bypass -File preparar-portable.ps1
    ./preparar-portable.sh

Descarga el motor y el modelo de sus sitios oficiales, comprueba que lo descargado es exactamente lo que debía ser, lo deja donde el programa lo espera y termina enseñándote el diagnóstico de tu máquina. Si se corta a mitad, se relanza y continúa donde se quedó. Y si alguna descarga falla, te dice qué fichero necesitaba, de dónde, cuánto pesa y dónde dejarlo, para que puedas terminarlo a mano.

La larga, si prefieres controlar tú cada pieza, está al final de este documento, en la sección de componentes necesarios. El detalle completo, incluido qué hacer si alguna de esas direcciones deja de existir, está en el documento INSTALACION.md de esta carpeta (en el repositorio, docs/instalacion-paso-a-paso.md).


Puesta en marcha en tres pasos


Primer paso: comprobar los componentes del sistema

Antes de arrancar o cargar el modelo en memoria, puedes verificar qué recursos detecta la aplicación ejecutando la orden de diagnóstico:

programator.exe --diagnostico

Esta orden analiza el equipo e imprime un resumen con la tarjeta gráfica detectada, la memoria VRAM libre, la disponibilidad de soporte CUDA en el motor, el modelo configurado, el cálculo de capas del modelo que pueden alojarse en la GPU y la carpeta de trabajo. Debajo añade la lista de los modelos que hay en la carpeta modelos/. No abre la ventana de la carpeta ni arranca el motor. La forma es esta; lo que va entre ángulos cambia en cada equipo:

    Programator 1.7.0 — asistente de código local en segundo plano

    GPU:                <tarjeta> · <memoria libre> libres de <memoria total>
    RAM:                <memoria disponible> disponibles de <memoria total> · sin tope para el modelo
    Motor:              llama-server con CUDA, en <ruta del motor>
    Modelo:             <fichero del modelo> · <capas> capas · <tamaño>
    Encaje:             en <tarjeta> (<memoria libre> libres) caben <n> de <capas> capas (piden <memoria>); las <resto> restantes irán por CPU y el ciclo será más lento; se pedirán <n + 1> capas
    Carpeta de trabajo: NO FIJA (elige la carpeta de trabajo en la ventana emergente)
    Modelos disponibles en <carpeta de modelos> para <tarjeta>, contando la tarjeta entera libre (la línea Encaje del arranque cuenta la memoria libre de ahora):
    - <fichero>: cabe entero; atiende <clases que le dio el banco>

Las capas que se pedirán son una más de las que caben, porque llama-server cuenta la salida del modelo como una capa más. La línea Encaje cambia de redacción según el caso: si caben todas las capas, si solo cabe una parte, si no cabe ni una capa, si no se pudo calcular, si usa las capas que el banco midió para ese modelo en esta tarjeta, si las capas las fija capas_gpu o, desde la 1.7.0, si el modelo es de una arquitectura cuya memoria Programator no sabe calcular, y entonces dice cuántas capas caben contando solo los pesos y que las capas las ajusta llama-server. Si el ciclo no va a atender ningún encargo con el modelo de la configuración, porque contando con la tarjeta entera no le cabe lo bastante, la línea no promete ninguna carga y un aviso justo antes dice por qué y qué puedes hacer. La línea Carpeta de trabajo dice la carpeta fijada en la configuración o, si no hay ninguna, cómo se elegirá. La línea RAM dice la memoria del equipo que queda disponible y, si has puesto un tope con motor.ram_maxima_mib, cuál es. En la lista de modelos disponibles, sin ese tope, un modelo cuenta como que cabe si al menos tres cuartas partes de sus capas entran en la tarjeta; si no, la línea dice cuántas entran y cuántas harían falta. De un modelo de mezcla de expertos que no cabe entero dice cuántas capas van a la tarjeta, de cuántas se quedan los expertos en la RAM y cuántos megas suman; si la RAM del equipo no da para tanto, el modelo se reparte por capas enteras y la línea dice por qué no se han movido los expertos. Con el tope, la línea dice cuántas capas van a la tarjeta y cuántos megas a la RAM, o que no cabe porque necesitaría más RAM de la que le das. Si el modelo de la configuración está en otra carpeta y en la de modelos hay otro con su mismo nombre, la línea de este dice que no se usa y qué fichero se carga.

Si el diagnóstico indica que falta el motor o el modelo, revisa la sección dedicada a los componentes necesarios.


Segundo paso: configurar el archivo programator.toml

El único parámetro imprescindible para arrancar es la ruta al modelo dentro de la sección [motor]. La carpeta del proyecto anfitrión en la que se ubica el canal de comunicación .gestor/canal/ puede fijarse en la clave ruta dentro de la sección [carpeta], pasarse como argumento de consola, o dejarse en blanco para elegirla a mano cada vez en la ventana que abre el programa.

Esa ventana aparece porque la clave preguntar_siempre de la sección [carpeta] viene puesta de fábrica. Si trabajas siempre en el mismo proyecto y prefieres que Programator se vaya solo a la última carpeta que usaste, pon esa clave en false y dejará de preguntar. La carpeta la recuerda en el archivo ultima-carpeta.txt, junto al ejecutable.

Todas las demás opciones cuentan con valores predeterminados adecuados para un funcionamiento equilibrado.


Tercer paso: iniciar la aplicación

Para comenzar el ciclo de trabajo, ejecuta el programa desde la terminal indicando la ruta del proyecto si no la fijaste en el archivo de configuración:

    programator.exe
    programator.exe --ruta "C:\ruta\a\tu\proyecto"

Al iniciarse, Programator entra en un bucle continuo de sondeo: examina periódicamente el canal, atiende los encargos dirigidos a él y publica sus entregas en su propio buzón. El servidor de inferencia, llama-server, no se lanza al arrancar: se lanza la primera vez que hay un encargo que atender, con el modelo que pide ese encargo. Para detener la ejecución de forma ordenada, pulsa Ctrl+C en la consola. Al hacerlo, el proceso secundario del servidor de inferencia, si Programator llegó a lanzarlo, se cerrará automáticamente junto con el arnés.

Programator determina la carpeta de trabajo evaluando cuatro fuentes por orden de prioridad: primero el parámetro --ruta en la línea de órdenes; en segundo lugar la clave ruta en programator.toml; en tercer lugar la ruta guardada en ultima-carpeta.txt si la carpeta todavía existe en el disco; y finalmente, si ninguna de las anteriores está disponible, muestra una ventana de diálogo para seleccionarla manualmente. La tercera fuente solo cuenta si has puesto preguntar_siempre = false en la sección [carpeta]: con el valor de fábrica, true, ultima-carpeta.txt no se usa y la ventana aparece en cada arranque en el que no haya --ruta ni ruta en la configuración. Así que, para que el programa pueda reiniciarse sin que nadie tenga que elegir la carpeta en pantalla, fija la carpeta con --ruta o con la clave ruta, o pon preguntar_siempre = false para que use la última que elegiste.


Tres formas de hablar con Programator

Programator lee los encargos del canal del proyecto, la carpeta .gestor/canal, y contesta en su buzón, programator.md. Lo que cambia de una forma a otra es quién escribe esos encargos.

Con un gestor de agentes, que es la recomendada. Abres desde el gestor Programator y el agente que dirige, por ejemplo Claude, sobre el mismo proyecto, y le dices al agente que lea .gestor/canal/COMO-ENCARGAR-A-PROGRAMATOR.md antes de mandarle nada. El gestor deja preparados el canal y la identidad de cada agente, y su vigilante avisa al agente en cuanto Programator responde. A cambio, hay que instalar el gestor y decirle la primera vez dónde está programator.exe.

Con un agente de pago, sin gestor. Arrancas Programator con --ruta sobre el proyecto y abres el agente en otra terminal, en la misma carpeta. Le dices que lea la guía, que escriba sus encargos en un buzón propio dentro de .gestor/canal cuya primera línea diga quién es, como # Bandeja de Claude 1, y que las respuestas llegan a programator.md. No hace falta nada más, pero la preparación la haces tú, y el agente solo se entera de las respuestas si lanza el vigilante que Programator deja en .gestor/vigilante o si mira el buzón de vez en cuando.

Escribiéndole tú, sin ningún agente, que no es lo recomendable. Creas tú un buzón en .gestor/canal, por ejemplo usuario.md, que empiece por # Bandeja de Usuario 1, y añades cada encargo al final, en una intervención nueva: una línea LATIDO: con la fecha y la hora, una línea en blanco y una línea que empiece por Para Programator: con lo que pides. No edites lo que ya estaba escrito. No gastas nada en un agente de pago, pero nadie revisa lo que entrega: la línea de la comprobación dice si una propuesta compila, no si hace lo que pediste, y el modelo local se equivoca. Revísalo tú todo antes de usarlo.


Avisos de inicio en la terminal

Para evitar confusiones sobre cuándo se puede empezar a enviar trabajo, Programator imprime en la consola un mensaje claro sobre su disponibilidad operativa.

Da igual abrir antes el agente o Programator. Si Programator nunca ha respondido en el canal del proyecto, atiende todo encargo dirigido a él, aunque se publicara antes de arrancar. Si ya respondió alguna vez, al arrancar por primera vez sin su registro de lectura toma una instantánea del canal y no vuelve a atender lo anterior. Al arrancar mira el canal enseguida, sin esperar al primer intervalo, anuncia que ya está escuchando e indica el intervalo de sondeo configurado.

En los arranques posteriores sobre proyectos ya conocidos, Programator detecta que ya existe un registro previo de lectura y avisa de inmediato de que está listo y escuchando, indicando la cadencia con la que revisará el buzón.

Al publicar la guía de trabajo en .gestor/canal/COMO-ENCARGAR-A-PROGRAMATOR.md, Programator muestra una indicación clara para el usuario, detallando la petición exacta que debe formularle a su modelo de pago habitual (Claude, ChatGPT, etc.) para que este acceda a la guía, conozca las capacidades de Programator y comience a coordinarse con él.


Novedades de la versión 1.8.0

Los modelos partidos en varios ficheros funcionan. Muchos modelos grandes se publican en trozos, con nombres como modelo-00001-of-00003.gguf. Programator los trata como un solo modelo: los descarga con --descargar-modelo, los lista, los mide con el banco y los retira enteros. Si una descarga se corta, la misma orden sigue donde estaba. Si falta algún trozo, el modelo no se usa y se dice cuál falta.

Los modelos de mezcla de expertos aprovechan mejor la tarjeta. Si uno no cabe entero, Programator deja en la RAM los expertos de las capas justas y sube lo demás a la tarjeta, sin que haya que configurar nada. Si tu programator.toml tiene escrito expertos_en_cpu = 0, sigue como estaba: para usar el reparto, cambia el 0 por "auto" o quita la línea.


Novedades de la versión 1.7.0

Programator ya no se niega a ejecutar el código del modelo cuando a tu equipo le falta una pieza del aislamiento, como en un Ubuntu 24.04 sin cambiar nada, en un núcleo sin Landlock o en un Windows que no crea el AppContainer: aplica las capas que sí funcionan, avisa una vez por sesión en la terminal, y con preparar: también en el registro técnico, de cuál falta, qué riesgo supone y cómo reforzarla, y lo ejecuta. Así el banco y preparar: funcionan sin configurar nada. En Linux, si el envoltorio no funciona y bwrap está instalado, usa el de bwrap. Con las carpetas de los sockets tapadas, el código aislado puede crear sockets UNIX y el multiprocessing.Pool de Python funciona dentro; con un núcleo anterior al 7.1 podría conectarse a un socket que algún programa deje fuera de esas carpetas, como el de las conexiones compartidas de SSH, y DEFECTOS-CONOCIDOS.md cuenta cómo reforzarlo: añadir esa carpeta a carpetas_tapadas o poner permitir_sockets_unix_con_tapas = false, a costa del multiprocessing.Pool. Las carpetas de LXD y la de Incus, cuyo socket da tanto como ser administrador, se tapan de fábrica si existen. Y el [preparar] de las fichas del banco, que en Linux va sin aislar, tiene sus propias cachés y su propia carpeta personal, nuevas para cada entrega, que el código del modelo no puede escribir. Sin tapas, un filtro le niega los sockets UNIX y el multiprocessing.Pool no funciona dentro; sin tapas ni ese filtro, no se ejecuta. Si prefieres que se niegue, como antes, pon exigir_aislamiento_completo = true en [comprobacion_local] de banco.toml y en [preparacion] de programator.toml. Cada hueco y cómo cerrarlo están en DEFECTOS-CONOCIDOS.md.

Un programator.toml de la 1.6.0 sigue valiendo, con cuatro excepciones. En Linux, un envoltorio de bwrap en [preparacion] (o en [comprobacion_local] de banco.toml) tiene que llevar ahora la marca {tapar_con_bwrap} y montar la raíz de solo lectura, con «--ro-bind / /» y «--dev /dev» en lugar de «--dev-bind / /», como trae el ejemplo: si no, las órdenes aisladas van sin esas carpetas tapadas, sin lo demás de solo lectura y sin sus espacios de procesos e IPC, porque detrás de bwrap Programator no puede ponerlos por su cuenta, y Programator lo avisa; con exigir_aislamiento_completo = true no se lanzan. Un envoltorio de unshare escrito a mano tiene que llevar también «--pid --fork --mount-proc --ipc», como el de fábrica. Y la clave carpeta de [preparacion] y el nombre de [agente] se comprueban ahora al arrancar, y si la carpeta queda vacía, es absoluta, lleva un tramo . o .., o alguno de los dos lleva un nombre que Windows leería de otra forma, Programator no arranca y dice por qué, donde la 1.6.0 lo aceptaba. Y si tienes órdenes previas en [preparacion], como cargo fetch, Programator avisa al arrancar y no las lanza cuando la propuesta es un fichero que sus herramientas leen por su cuenta, como un Cargo.toml, un build.rs o un package.json; si esas órdenes solo descargan, pon previas_sin_ejecutar_codigo = true en la sección de esa extensión y se lanzan siempre. Y el comprobador de [verificacion] y las órdenes aisladas de [preparacion] ya no reciben todas tus variables de entorno, sino las de variables_heredadas, y las aisladas solo leen lo que dice lectura_del_codigo: si las tuyas necesitan otra variable, como JAVA_HOME, o una herramienta instalada en otro sitio, añádela a esa clave de su sección. La sección [verificacion] admite una clave nueva, variables_heredadas, y las de [preparacion] y [comprobacion_local], lectura_del_codigo, escritura_del_codigo, ficheros_de_los_antepasados, carpetas_tapadas, variables_heredadas, hilos_maximos, grupo_de_control, tamano_de_las_tapadas_mib, disco_maximo_mib, salida_maxima_mib, divisor_de_lo_libre, tareas_minimas_del_codigo, exigir_aislamiento_completo, permitir_sockets_unix_con_tapas y envoltorio_de_respaldo, [preparacion] también memoria_maxima_mib y [comprobacion_local] también variables_heredadas_para_preparar, todas opcionales y con su valor de fábrica.

En Linux, el script de preparación de la 1.6.0 dejaba un motor que no arranca: no ponía en su sitio unos enlaces entre las bibliotecas del motor ni las bibliotecas de CUDA. Ya está corregido. Si lo instalaste con aquel script, cierra Programator, copia encima de aquella carpeta lo que hay dentro de la carpeta de este paquete (tu programator.toml no viene en él y se queda; banco/banco.toml, los encargos de serie de banco/encargos/ y plantillas/ se sustituyen, así que guarda copia si los has cambiado) y lanza allí el preparar-portable.sh nuevo sin la opción --rehacer, y con --sin-modelo si usas un modelo tuyo: lo reconoce y lo repara, sin volver a bajar el modelo que ya tengas. INSTALACION.md cuenta los dos casos que no reconoce. La descarga del motor que hacía la propia 1.6.0 en Linux tenía el mismo fallo; si sigue en la carpeta herramientas, la 1.7.0 la completa sola, y si la 1.6.0 llegó a rechazarla, DEFECTOS-CONOCIDOS.md cuenta qué hacer.

El motor de fábrica pasa a la b13368, la compilación de la versión estable v1.2.0 de llama.cpp, que es la que instalan los scripts de preparación. La b12977 sigue en la lista de compilaciones comprobadas, y es a la que vuelve programator.exe --motor-anterior. Si ya tienes la b12977 instalada con los scripts, Programator la pone al día solo, como cuenta la novedad de la 1.6.0 sobre la puesta al día del motor. También si la 1.6 ya había descargado la b13368 y no llegó a usarla: la 1.7.0 no la vuelve a descargar, la da por suya al ver que la lista la comprobó también con la 1.7.0, dice que ya está descargada y la adopta al arrancar la vez siguiente. Si después vuelves a la 1.6, también la adopta. Y si la compilación la descargó la propia 1.7.0, su ficha dice la más antigua de las versiones de Programator con que la lista la da por comprobada, sin contar las anteriores a la 1.6.0, que no ponen al día el motor ni leen esa ficha: la 1.6.0 en el caso de la b13368. Así que, si la lista la da por comprobada también con la 1.6, la 1.6.0 la adopta si vuelves a ella, aunque la lista nombre además una versión anterior o añada la 1.6 después de que la descargaras. Si la lista solo la da por comprobada con la 1.7, la 1.6.0 no la adopta, y mientras esa descarga siga en la carpeta herramientas tampoco adopta la compilación que hubiera descargado para ella, y su puesta al día decide bajar esa en lugar de adoptarla: si vuelves a la 1.6.0 en ese caso, borra la carpeta herramientas/motor-bNNNNN de esa descarga, y la 1.6.0 adopta la suya. Si una compilación descargada y todavía sin usar desaparece de la lista de compilaciones comprobadas, Programator la borra y lo dice la próxima vez que lea la lista, para no usar una compilación que se ha retirado; si la lista la sigue dando por comprobada con otra versión de Programator de las que lleva su ficha, la deja descargada para esa y lo dice. Sin red no puede saberlo, y la comprobará con tu tarjeta y tu modelo antes de usarla, como siempre. Si falla la descarga de una compilación más nueva y ya había otra descargada, el aviso dice que al próximo arranque se usará esa. Y al pasar a una compilación nueva, Programator borra las descargadas que quedaron atrás, que ya no hacen falta, también las que se quedaron a medias; la que no puede borrar te la dice. Las carpetas herramientas/motor-bNNNNN son suyas: no guardes ahí un motor tuyo. Si el cambio del motor se corta a la mitad, al adoptar una compilación o con --motor-anterior, el arranque siguiente lo termina o lo deshace, y el motor queda entero. Y si abres dos Programator con la misma carpeta herramientas, solo uno a la vez toca el motor y sus descargas; el otro arranca igual y te lo dice. La 1.6.0 no sabe nada de esto: no la abras a la vez que la 1.7.0 con la misma carpeta herramientas.

El registro de modelos ya no pierde las notas que midió un banco anterior a la 1.4.0. Desde la 1.4.0, la nota del fichero limpio y la de la familia uso medidas con el banco anterior no cuentan, porque entonces una respuesta que no decía nada valía un 5; pero además, cada vez que Programator reescribía el registro, al anotar una tanda, al completar el origen de un modelo, al retirarlo o al sacar en la revisión de modelos los que ya no sirven, las borraba del fichero sin decirlo. Ahora se quedan en el fichero tal como se midieron y solo no cuentan. Las que ya se borraron no vuelven solas: si guardas una copia anterior de registro-de-modelos.toml, están en ella. Al volver a anotar uno de esos modelos, la orden dice que esas dos notas pasan de sin medir a la nueva.

El cálculo de cuántas capas caben en la tarjeta es ahora igual que el de llama.cpp b13368 en los modelos con ventana deslizante (Gemma 2, 3 y 4, gpt-oss, Cohere 2 y otros), en los recurrentes e híbridos (Mamba, Granite 4, LFM2, Qwen3-Next, Qwen 3.5, Qwen4 y otros), en los de atención latente (DeepSeek V2, Mistral Small 4), en los que reutilizan la caché de otras capas (Gemma 3n y Gemma 4) y en los que no tienen caché, como los de embeddings de la familia BERT. Antes, en la mayoría de esos casos pedía memoria de más, y en los recurrentes, de menos.

Con las arquitecturas cuya memoria Programator no sabe calcular todavía, como DeepSeek 3.2, Kimi Linear o MiniMax M3, y con motor.capas_gpu en auto, las capas las ajusta el propio llama-server al cargar el modelo, dejando libre el margen de la tarjeta y lo que quite motor.vram_maxima_mib. Con ellas, expertos_en_cpu en auto no mueve nada. Si mandas algo al procesador con un número en expertos_en_cpu o ffn_en_cpu, o con tensores_en_cpu, ese ajuste no es posible y Programator te pide un número en capas_gpu en vez de cargar el modelo. Cuando las capas las decide Programator, arranca el motor con --fit off, para que llama-server no vuelva a medir la memoria.

La lista de compilaciones comprobadas ya no admite una entrada sin pre-tokenizadores: una lista así se descarta y Programator sigue con la que lleva dentro. Y el registro técnico guarda por fin la verbosidad del motor, como se cuenta en su apartado.

La ayuda de --ayuda nombra el fichero de defectos con el nombre que lleva en este paquete, DEFECTOS-CONOCIDOS.md, y dice que -h es su forma corta.

Al cortar una orden por tiempo, como un comprobador o unas pruebas que no terminan, muere también todo lo que ella lanzó, y lo que deja en marcha al terminar también. En Windows cada orden y el motor van en un Job, y el motor muere con Programator aunque este se cierre de golpe. En Linux cada orden va con un vigía, otro proceso de Programator que la mata entera, también lo que se salió de su grupo, si Programator muere por cualquier camino, kill -9 incluido. El motor se cierra con Ctrl+C, al cerrar la terminal y con kill, y con kill -9 también muere, porque se lanza ligado a Programator y el propio sistema lo cierra cuando Programator desaparece.

En Linux, el código del modelo que se ejecuta, las pruebas ocultas del banco y las órdenes aisladas de preparar, queda además apartado de tus ficheros con Landlock, una protección del núcleo: solo lee lo que necesita para ejecutarse y solo escribe en su carpeta de trabajo y en la de cachés. Hace falta Landlock en su versión 3 o posterior, que llegó con Linux 6.2; sin él, el código se ejecuta con las demás capas y Programator avisa de que puede leer y escribir tus ficheros. Lo que puede leer y escribir se amplía con las claves lectura_del_codigo y escritura_del_codigo, en [comprobacion_local] de banco.toml y en [preparacion] de programator.toml. Además puede leer, si existen, el Cargo.toml, el .cargo/config.toml y el .cargo/config de cada carpeta que contiene a la suya y la configuración de cargo de tu usuario, que cargo busca subiendo de carpeta y sin los que no arranca en la copia de preparar; la clave ficheros_de_los_antepasados cambia esa lista, y DEFECTOS-CONOCIDOS.md cuenta lo que supone. En Windows no hace falta: allí cargo se salta los ficheros que el AppContainer no puede leer y sigue. Ese código ve además vacías las carpetas /run, /var/run, /tmp, /var/tmp y /dev/shm, donde dejan sus sockets los servicios de tu equipo, como el bus de sesión, Docker o las pantallas, y donde cualquier otro programa puede dejar el suyo: así no llega a ellos aunque el núcleo sea anterior al 7.1, el primero en que Landlock sabe cortar esas conexiones. Lo que necesita de dentro, como su carpeta si la tanda está en /tmp, se le deja, y puede escribir en ellas, porque son suyas: los semáforos con que Python reparte el trabajo entre procesos, en /dev/shm, funcionan, y lo que escribe no llega a las carpetas de tu equipo. La clave carpetas_tapadas cambia la lista; si la escribes, pon primero esas cinco, porque si deja fuera alguna que exista en tu equipo, el código no puede crear sockets UNIX, como si no hubiera tapas, y Programator avisa nombrando la que falta. Con bwrap como envoltorio, que es lo que hace falta en Ubuntu 24.04 y posteriores, las tapa bwrap con la marca {tapar_con_bwrap} que trae el ejemplo; si no se pueden tapar, ese código se ejecuta sin ellas y Programator lo avisa.

Ese código, en Linux y en Windows, ya no recibe las variables de entorno de Programator, donde podría haber una clave como un GH_TOKEN: solo las del sistema que lista variables_heredadas y las de la tanda. En Windows sí puede leer del registro las variables guardadas de tu usuario, como cuentan los defectos conocidos. En Linux, además, todo lo que ve fuera de su carpeta de trabajo, la de cachés y las tapadas es de solo lectura, así que no puede cambiar los permisos, el dueño ni las fechas de tus ficheros; corre en un espacio de procesos propio, sin ver ni poder mandar señales a tus programas, y en un espacio IPC propio, sin alcanzar su memoria compartida, sus colas ni sus semáforos; con un llavero de sesión del núcleo nuevo y vacío, sin las claves que guarde tu sesión; y tiene topes de memoria (memoria_maxima_mib), de todos sus procesos juntos y de cada uno, de tareas de todos juntos (hilos_maximos) y de lo que ocupa cada carpeta tapada (tamano_de_las_tapadas_mib). Los topes de todos juntos van en un grupo de control que crea systemd para tu usuario (grupo_de_control), en el que tus programas de fuera no cuentan; su tope de tareas no pasa de la mitad de lo que tu usuario tiene libre al empezar, para que tus programas no se queden sin procesos, y si eso no llega a 64 tareas, o a hilos_maximos si es menor, el código va con las que quepan, como poco una, y Programator lo avisa; si en tu equipo no funciona, Programator lo avisa y el código va sin él, con la memoria limitada solo para cada proceso y el mismo tope de tareas, que se pone el código al arrancar. Programator comprueba todo eso antes de cada orden: si la orden no corre en su carpeta, no la ejecuta, y si falta otra cosa, la ejecuta con lo que haya y lo avisa. En Windows ese código corre ahora en un AppContainer, uno por carpeta de trabajo, sin red y sin ver lo que no se le concede, como tu carpeta personal o la carpeta de otra orden, además de con integridad baja y en un Job. Programator le concede su carpeta, y lo retira al terminar, y la lectura de las herramientas de lectura_del_codigo, que ahora vale también en Windows, de la del programa de la orden y de programator.exe. Ese permiso de las herramientas, y la entrada al escritorio de la sesión que la caja necesita para arrancar, se dan a una capacidad de Programator y se quedan puestos: el de las herramientas se retira con icacls, como dice el Manual, y la entrada al escritorio desaparece al cerrar la sesión. Si Programator se cierra de golpe con una orden en marcha, el perfil de la caja y el permiso de su carpeta los borra la siguiente vez que vaya a ejecutar código. Si Windows no deja crear el AppContainer, ese código se ejecuta con integridad baja y en el Job, y Programator lo avisa. La excepción es todo lo que lanzan las fichas del banco, su preparar y sus pruebas ocultas: va con el bash de Git for Windows, que no arranca dentro de un AppContainer, así que corre fuera de él, como antes, con integridad baja, en el Job y con las variables de la lista. Ese código no puede escribir en tus ficheros, pero sí leer lo que tú puedes leer, también tu carpeta personal, y su red solo se vigila. Si no lo quieres, pasa el banco con una cuenta de Windows aparte, pásalo en Linux o apaga las pruebas ocultas con activa = false en [comprobacion_local] de banco.toml; el Manual y los defectos conocidos lo cuentan.

El registro de la sesión dice en Linux qué la cerró: Ctrl+C, una señal de terminar o el cierre de la terminal, y Programator sale con el código de esa señal. En Windows dice que llegó un aviso de la consola, porque no se sabe si fue Ctrl+C, Ctrl+Break o que se cerró la ventana.

El tope de vram_maxima_mib manda también sobre un número de capas escrito a mano. Con las arquitecturas cuya memoria Programator no calcula, ese tope solo cuenta los pesos, y la caché va aparte.

Los nombres de fichero que Windows leería de otra forma, como los acabados en punto, los que llevan dos puntos o los de sus dispositivos, como CON o NUL, ya no se aceptan en las rutas que pide el modelo, en todos los sistemas.

El comprobador de las propuestas recibe solo las variables de entorno de la clave variables_heredadas de [verificacion], y no el entorno entero de Programator, donde podría haber una clave. Su salida no se le enseña al modelo si cita un fichero de fuera del proyecto, una ruta de red o de dispositivo, o si la propuesta de Rust usa include!, include_str!, include_bytes!, env! u option_env!.


Novedades de la versión 1.6.0

Un programator.toml de la 1.5.0 sigue valiendo tal cual: la única clave nueva es opcional y trae su valor de fábrica.

El motor al día sin romper Programator. El fichero motor/compatibles.toml, que va en este paquete, es la lista de compilaciones de llama.cpp comprobadas con Programator, con lo que reconoce cada una y las huellas de sus paquetes. Los scripts de preparación instalan la de fábrica de esa lista y dejan en herramientas/motor.toml cuál han instalado.

Programator pone al día su motor. La clave motor de la sección [actualizaciones], "automatico" de fábrica, hace que al arrancar mire en GitHub si hay una compilación comprobada más nueva, la descargue en segundo plano comprobando sus huellas y, en el arranque siguiente, la compruebe con tu tarjeta y tu modelo antes de usarla. Si no pasa, no se usa y no se vuelve a probar. La anterior queda guardada, y programator.exe --motor-anterior vuelve a ella. Con "avisar" solo te lo dice, y con "nunca" no consulta nada.

La orden programator.exe --comprobar-motor, seguida de un llama-server y de un modelo, comprueba de una vez que ese motor atiende todo lo que Programator le pide, y dice en qué punto falla.

Programator dice cuándo un modelo es más nuevo que el motor: antes de lanzarlo, compara la arquitectura y el pre-tokenizador del modelo con lo que reconoce tu compilación y, si no los reconoce, no lo lanza y te dice qué compilación comprobada sí lo hace. La tabla de modelos tiene una columna con eso, y ni la tabla ni la revisión eligen un modelo que tu motor no carga. Cuando hay un fallo del motor de una causa conocida, Programator escribe un enlace a un aviso de GitHub ya redactado, sin rutas ni nada de tu trabajo, que solo se envía si lo abres tú.


Novedades de la versión 1.5.0

Un programator.toml de la 1.4.0 sigue valiendo tal cual.

Una cita no es un encargo. Un Para Programator entre comillas angulares, dobles o tipográficas, o entre acentos graves, dentro de la misma línea, ya no es un encargo; las comillas rectas y los acentos graves solo citan si se cierran después en la misma línea: así un agente puede citar en su buzón lo que otro pidió sin que Programator lo atienda. Hasta ahora, un informe que citaba encargos antiguos hacía que Programator los atendiera todos al arrancar.

Un encargo con forma de encabezado, ## Para Programator, termina también en la siguiente línea LATIDO: o en una línea ---, no solo en el encabezado siguiente, para que no se le sume lo que el agente escribe después. Uno de esta forma que ya se había atendido con una versión anterior no se vuelve a atender por este cambio.

Un canal antiguo no se atiende entero. Si Programator ya había respondido en un canal que viene de antes del registro de encargos, un buzón que no conocía se da por visto, en vez de atenderse desde el principio.

Lo que se envía al modelo cabe. Programator pregunta al motor cuántos tokens ocupa cada conversación, en vez de estimarlos, y solo estima si el motor no sabe contarlos, con motor.bytes_por_token, que pasa a valer 2. Las novedades del canal no pasan de motor.tope_novedades_porcentaje de la ventana, un 25 de fábrica: de cada buzón llega lo más reciente y una línea que dice cuánto se omitió. Siempre queda sitio para la respuesta, motor.reserva_para_la_respuesta, 4096 tokens: lo que no lo deja no se envía, y el encargo se cierra con un aviso que dice cuánto ocupaba y cuánto cabe. Un rechazo del motor por no caber ya no se reintenta, y un encargo que termina sin respuesta del modelo queda cerrado, no como atendido.

El registro técnico de la sesión. Programator deja en .gestor/<agente>/sesion.log lo que hizo en la última sesión, solo con datos técnicos, para saber cómo se produjo un fallo y por dónde investigarlo. Nunca guarda nada de tu trabajo. Lo explica el apartado El registro técnico de la sesión, más abajo. La salida de llama-server sigue viéndose en la terminal como antes.


Novedades de la versión 1.4.0

La 1.4.0 trae también lo que se preparó como 1.3.0, que no se publicó por separado. Un programator.toml de la 1.2.0 sigue valiendo tal cual.

La tabla de modelos para tu equipo. La orden programator.exe --modelos escribe en revisiones/modelos/modelos.md, en la carpeta de instalación, una tabla con los modelos de unas organizaciones conocidas que tienen GGUF para llama.cpp, se bajan sin cuenta y admiten herramientas. De cada fichero dice si cabe entero en tu tarjeta, con parte en la RAM o no cabe; su contexto y en qué destaca; su licencia, con un aviso si tiene condiciones; sus likes y descargas; el muestreo que recomienda su autor, si tu motor reconoce su arquitectura (y, si no, qué compilación comprobada la reconoce), y lo que el banco midió de él en tu tarjeta. Marca el que Programator elegiría, que nunca es uno que tu motor no carga. Si pides descargar uno que tu motor no carga, --descargar-modelo te lo dice y solo lo baja si contestas «sí». La lista de organizaciones se amplía con la clave procedencias de la sección [revision]. La tabla se guarda una semana (refrescar_tabla_cada_dias) y, si Hugging Face no contesta, se queda la anterior y se dice por qué.

Por el canal. Cualquier agente puede pedir la tabla escribiendo Para Programator: modelos:, y quien puede ordenar revisiones le pide que pruebe uno con modelos: probar seguido del repositorio y del fichero: Programator lo descarga comprobando su huella, le pasa el banco y lo anota. Como toda revisión, se pide con Programator abierto en su carpeta de instalación. Cada mes, Programator recuerda en la terminal que puedes pedir la tabla y deja el aviso en el canal a quien puede ordenar revisiones; la clave recordar_la_tabla lo cambia a cada semana o lo apaga. La revisión mensual saca sus candidatos de la misma lista, y busquedas pasa a ser un filtro opcional por el nombre del repositorio: si tu programator.toml trae las tres búsquedas de antes, déjala vacía.

Tú decides cuánta memoria das al modelo. Junto al tope de la tarjeta, motor.vram_maxima_mib, llegan motor.ram_maxima_mib, el tope de RAM para lo que no cabe en la tarjeta, y motor.reserva_ram_mib, la RAM que se deja siempre al sistema. Con un tope de RAM puedes usar modelos mayores que tu tarjeta, a cambio de velocidad, y Programator solo carga el que cabe en lo que le das. El informe de arranque tiene una fila RAM, y la revisión de modelos aplica los dos topes. Sin ram_maxima_mib todo funciona como en la 1.2.0.

Cancelar un encargo surte efecto a media respuesta: Programator corta la respuesta del modelo en unos dos segundos, en lugar de esperar a que termine.

El mismo programator.toml vale en Windows y en Linux, porque el nombre de llama-server se busca según el sistema. En Linux, el intento de conexión del código del modelo se anota y se corta, como ya pasaba en Windows. Y no quedan dependencias abandonadas: las fechas ya no dependen de chrono, y el diálogo para elegir carpeta ya no arrastra piezas de D-Bus sin mantenimiento.

En el banco, auditar un fichero limpio solo da la nota máxima si la respuesta dice SIN HALLAZGOS en una línea propia. Las notas de esa clase y de la familia uso medidas con una versión anterior se leen como sin medir, y al arrancar Programator dice qué modelos son y cómo volver a medirlos.


Novedades de la versión 1.2.0

El motor arranca protegido. llama-server exige ahora una clave en cada petición y solo acepta las de tu propio equipo, así que una página web abierta en el navegador ya no puede mandarle trabajo. Con la clave de la sección [motor] en "auto", que es como viene, Programator inventa una nueva en cada arranque y la guarda en .clave-del-motor, junto a la configuración. Si en el puerto hay un llama-server que no la acepta, Programator no lo usa y te dice qué hacer.

Un encargo ya atendido no se vuelve a atender por editar lo de alrededor, y ninguno se pierde. Cada encargo tiene su ficha en el registro de encargos y se reconoce por quién lo pidió, cuándo y qué dice, no por dónde cae en el buzón. Corregir algo antiguo o que el editor cambie los saltos de línea ya no hace que se vuelva a atender lo atendido, y un buzón que se está escribiendo se deja para la vuelta siguiente. Si cambias el texto de un encargo ya atendido, se atiende otra vez, y la respuesta lo avisa con Segunda atención.

Los encargos se ordenan y se cancelan. Una línea Prioridad: alta, normal o baja adelanta o retrasa un encargo. Para Programator: cancelar: seguido de la etiqueta, el nombre o el identificador de otro encargo lo retira, sin gastar el modelo si aún no había empezado. Solo cancela quien encargó. Las peticiones de revisión que no necesitan el motor ya no esperan a que cargue el modelo.

Programator sabe en qué quedó cada propuesta. Las anota en .gestor/programator/entregas.toml. El agente que encargó dice aceptada: o rechazada: seguido del nombre de la propuesta, y si no lo dice, Programator lo deduce cuando encuentra el fichero en el proyecto. El modelo ve lo que ya entregó y en qué quedó, y la revisión mensual de modelos cuenta las aceptadas y las rechazadas de cada uno.

Las propuestas se prueban sin tocar el proyecto. Con preparar: seguido del nombre de la propuesta, en y la ruta donde iría, Programator copia el proyecto a .gestor/programator/preparacion, pone la propuesta en su sitio, baja las dependencias con las órdenes previas de la sección [preparacion] y ejecuta allí las demás aisladas: con integridad baja y un Job en Windows, y en Linux sin red y apartadas de tus ficheros con Landlock. Contesta con lo que pasó en cada orden y lo que cambiaría. En Ubuntu 24.04 y posteriores hace falta tener instalado bwrap: desde la 1.7.0, Programator lo usa solo si funciona, sin configurar nada. Si no, las órdenes se lanzan sin red propia ni carpetas tapadas, y Programator lo avisa.

Un modelo que no cabe entero puede dejar en el procesador solo una parte de cada capa. La sección [motor] trae claves nuevas para eso: ffn_en_cpu, expertos_en_cpu, cache_en_cpu, cache_k, cache_v, modo_de_carga y tensores_en_cpu. Con los valores de fábrica, el motor arranca como en la 1.1.0, más la clave. El informe de cada tanda del banco dice además qué margen de memoria hizo falta de verdad en tu tarjeta.


Novedades de la versión 1.1.0

Los modelos que faltan se reponen. El registro guarda ahora de qué repositorio y fichero de Hugging Face salió cada modelo. Si falta en la carpeta modelos uno que, según lo medido en tu tarjeta, sigue siendo el mejor en algo, o el de programator.toml, Programator lo avisa al arrancar y explica cómo pedir la revisión. Al pedir revisión: buscar, o con programator.exe --revision-buscar, se vuelve a bajar con su nombre de siempre y se comprueba que es el mismo fichero que se midió. Los que faltan y ya no ganan nada se marcan retirados en el registro, con sus cifras. Un modelo sin fichero ya no cuenta en la propuesta de la revisión, y programator.exe --retirar-modelo retira del registro uno cuyo fichero ya no está, sin borrar nada.

El arranque se lee mejor. Lo que Programator escribe en la terminal al arrancar sale en bloques separados por una línea en blanco: cada aviso de la configuración, el del comprobador de Python, el informe, la lista de modelos, el aviso de versión, la guía y lo que hay que hacer si no hay modelos. Si falla el arranque, el consejo de qué hacer depende de qué falló, la carpeta de trabajo, el motor o el resto de la configuración, y ya no de las palabras que aparezcan en la ruta de tu proyecto.

El aviso de versión nueva ya no hace esperar. La consulta a GitHub corre mientras Programator mide la máquina y su resultado sale después de la lista de modelos. Sale por el proxy del sistema, el de las variables de entorno o, en Windows, el de las opciones de internet. Si no se puede comprobar, dice por qué, sin dejar de decir que no hace falta hacer nada. La configuración sigue en la sección [actualizaciones], con sus tres claves de siempre; un tiempo de espera de cero se rechaza avisando.

Dos ajustes nuevos en programator.toml. La clave flash_attn de la sección [motor] elige la atención rápida del motor: "on", que es lo que Programator usaba siempre y vale si no la escribes, "off" o "auto"; el fichero de ejemplo explica qué cuesta cada opción. La clave maximo_salida_al_modelo de la sección [verificacion] dice cuántos caracteres ve el modelo de lo que contesta un comprobador que rechaza su propuesta: 1200 si no la escribes, que es lo de siempre; súbela si tu modelo tiene más contexto.

Si cambias el nombre del agente con la opción nombre de la sección [agente], las propuestas van a .gestor/candidatos/ seguido de ese nombre en minúsculas, como su buzón; antes iban siempre a .gestor/candidatos/programator. Con el nombre de fábrica no cambia nada.

Los textos que lees son más limpios: ya no enseñan valores tal como los guarda el programa, las rutas salen como las escribe el sistema y con una sola cosa se dice en singular.

Las entregas dicen más. Si una propuesta no pasa la comprobación, la línea del arnés dice por qué, con la línea del error del comprobador. Si el arnés le deniega algo al modelo, como una propuesta con un nombre que la sacaría de su carpeta, la respuesta lo cuenta en un apartado propio. La línea de memoria ya no dice más capas en la tarjeta que las del modelo, y el acuse RECIBIDO lleva la hora en que se leyó el encargo.


Novedades de la versión 1.0.0

Quien encarga dice quién es. Programator solo sabe la identidad de quien le encarga algo por la primera línea de su buzón, que tiene que ser # Bandeja de seguida de su identidad, por ejemplo # Bandeja de Claude 1, la misma cabecera que pone Gestor Agentes. No la deduce del nombre del fichero. Si falta, la respuesta se publica igual, pero dice qué línea falta y no avisa a nadie; la ventana también lo avisa.

Las respuestas despiertan a quien encargó, y a nadie más. Cada respuesta empieza con una línea Para seguida de la identidad de quien encargó, dos puntos y respuesta a, con el nombre corto del encargo, por ejemplo Para Claude 1: respuesta a escribe sat.py. Si el encargo trae una etiqueta, debajo va RECIBIDO, la hora, dos puntos y la etiqueta. Cualquier otro Para que aparezca en la respuesta se escribe en minúscula para no despertar a nadie. Un encargo es para Programator si una línea lleva Para Programator, con la P mayúscula, en cualquier punto de la línea, con las mismas reglas que Gestor Agentes. Desde la 1.5.0 hay una excepción: un Para citado dentro de esa misma línea, entre comillas o acentos graves, no es un encargo, como explican las novedades de la 1.5.0.

El vigilante del canal. Al arrancar en un proyecto, si en .gestor/vigilante/ no hay ningún vigilante, Programator copia allí el que trae en su carpeta vigilante/. Nunca reemplaza uno que ya exista. La guía del canal le dice al agente que lo lance tras cada encargo, para enterarse en cuanto Programator responde.

El registro de encargos. Cada encargo tiene su ficha en .gestor/<agente>/encargos/, con el estado en que está, y sigue ahí aunque cierres Programator. Un encargo que no se puede atender porque el modelo no termina de cargar a tiempo, porque el motor se cierra o porque la entrega no se puede publicar sigue pendiente, y cada pasada atiende los pendientes por orden de llegada. Editar lo anterior de un buzón o cambiar sus saltos de línea no hace que se vuelva a atender nada. El tiempo que se espera a que cargue un modelo lo fija motor.espera_de_carga_segundos, 300 de fábrica, y ciclo.intentos_por_encargo dice tras cuántos intentos fallidos, 2 de fábrica, se cierra el encargo y se responde a quien lo pidió con el motivo.

Qué modelos hay. Al arrancar, y en el diagnóstico, Programator lista los modelos de la carpeta modelos/, dice si caben en la tarjeta y qué clases de encargo atiende cada uno según el banco. Un modelo cuenta como que cabe si al menos tres cuartas partes de sus capas entran en la tarjeta. Si ninguno cabe, o la carpeta está vacía, lo dice en la terminal y, si la configuración dice quiénes pueden ordenar la revisión de modelos, lo deja escrito en su buzón dirigido a ellos, sin descargar nada.

La revisión de modelos se hace en la carpeta donde está instalado Programator, que es donde están los modelos y el banco. Quién puede pedirla por el canal se dice con identidades, en la opción identidades_que_ordenan de la sección [revision]; la antigua buzones_que_ordenan ya no vale y Programator avisa al arrancar si la encuentra. Si Programator trabaja en otro proyecto, un encargo de revisión se contesta explicando cómo hacerla en la carpeta de instalación, y no hace nada más.

Las propuestas de Python se comprueban con el Python del equipo si no has configurado otra cosa, como se explica al final de este documento, en el apartado de incidencias frecuentes.


Ficheros que escribe Programator en el proyecto de trabajo

Programator opera de manera respetuosa con el proyecto anfitrión y nunca escribe archivos en la raíz de su repositorio. Toda su actividad queda confinada en las siguientes rutas.

En estas rutas, <agente> es el nombre del agente en minúsculas, programator salvo que cambies agente.nombre en programator.toml.

El fichero .gestor/<agente>/PROGRAMATOR.md contiene instrucciones y normas específicas del proyecto anfitrión. Se genera únicamente si no existe previamente y jamás se sobrescribe en arranques posteriores. Este archivo debe ser editado por el equipo para detallar las convenciones de código. Si el proyecto ya tiene un PROGRAMATOR.md en su raíz, de una instalación anterior a la 0.9.0, se usa ese y no se crea otro. Ten en cuenta que muchos proyectos, entre ellos los que coordina Gestor Agentes, ignoran la carpeta .gestor/ en git: en ese caso este fichero tampoco entra en el repositorio, y si quieres versionarlo tendrás que añadir una excepción para él en el .gitignore.

El fichero .gestor/canal/COMO-ENCARGAR-A-PROGRAMATOR.md es la guía de uso dirigida a los demás agentes y desarrolladores que interactúan en el canal. Se actualiza en cada arranque para reflejar con exactitud las herramientas disponibles y las reglas vigentes.

El fichero .gestor/<agente>/lectura.json es el registro interno de punteros y huellas de lectura del canal. Permite recordar qué partes de los buzones ya han sido leídas para procesar exclusivamente los contenidos nuevos.

El fichero .gestor/<agente>/latido.json es el archivo de estado en tiempo real que refleja la actividad del arnés.

La carpeta .gestor/<agente>/encargos/ es el registro de encargos: un fichero por encargo, con su estado. Si una ficha no se entiende, Programator la aparta con la extensión .ilegible y lo avisa. Si vienes de la 1.1.0, su cola, pendientes.toml, se traslada al registro en la primera vuelta y queda renombrada como pendientes.toml.migrado.

El fichero .gestor/<agente>/entregas.toml anota cada propuesta que escribe y en qué quedó: aceptada, rechazada o todavía sin saber.

La carpeta .gestor/<agente>/preparacion/ guarda las copias del proyecto donde se prueba una propuesta cuando se pide con preparar:, sin tocar el proyecto de verdad. Si escribes la clave carpeta de la sección [preparacion], van donde diga.

El fichero .gestor/<agente>/recordatorio-de-la-tabla.toml guarda cuándo recordó por última vez que se puede pedir la tabla de modelos, para no repetirlo antes de tiempo.

El fichero .gestor/<agente>/encaje-historico.log va acumulando cómo se repartió el modelo entre la tarjeta y el procesador: una línea en cada arranque y, por cada encargo, la misma línea Memoria que lleva su entrega.

Los ficheros .gestor/<agente>/conversacion-<marca>.jsonl guardan la conversación de cada encargo con el modelo. Solo se escriben si pones agente.registro_de_conversacion = true; de fábrica está apagado.

El fichero .gestor/<agente>/sesion.log es el registro técnico de la última sesión: se vacía en cada arranque y sirve para saber cómo se produjo un fallo y por dónde investigarlo. Se explica en el apartado siguiente.

Las carpetas .gestor/<agente>/verificacion-<marca>/ son donde trabaja el comprobador de cada propuesta, dentro del proyecto y no en la carpeta temporal del sistema. Se borran al terminar cada comprobación.

El fichero .gestor/canal/<agente>.md es su buzón, donde publica sus entregas; lo ya atendido pasa a .gestor/canal/historico-<agente>.md.

El fichero .gestor/canal/estado.md lo escribe cuando el modelo reserva un fichero con la herramienta de reservas; la línea de la reserva se quita sola al cerrar el encargo.

La carpeta .gestor/candidatos/ seguida del nombre del agente en minúsculas, .gestor/candidatos/programator/ con el de fábrica, guarda las propuestas de código que escribe con escribir_propuesta, para que otro agente las revise antes de llevarlas al proyecto.

La carpeta .gestor/candidatos/poda/ guarda, al cerrar un encargo escrito bajo un encabezado «## Para Programator» (la forma antigua), una propuesta de poda del buzón de quien lo encargó: un fichero con el buzón podado y otro con lo que se archivaría. Es solo una propuesta: el buzón del otro agente no se modifica. Los encargos de una sola línea «Para Programator: …» no la tienen, porque ese buzón mezcla los encargos de todos y cada agente poda su propia bandeja.

La carpeta .gestor/vigilante/ recibe una copia del vigilante del canal si no había ninguno, como se explica en las novedades de la 1.0.0.


El registro técnico de la sesión: sesion.log

Qué es. Un fichero de texto en .gestor/<agente>/sesion.log con lo que hizo Programator en su última sesión, contado solo con datos técnicos. Se vacía cada vez que arranca; mientras dura la sesión no tiene tope y crece con ella. Si no se puede escribir, la terminal lo avisa una vez y Programator sigue sin él. Su único fin es depurar: que, si Programator falla, se sepa cómo pasó y por dónde empezar a arreglarlo, aunque la terminal ya esté cerrada.

Cómo es cada línea. Fecha y hora, quién la escribe (programator o llama-server), una letra de gravedad (I información, W aviso, E error) y el suceso. Los sucesos salen de una lista cerrada que define el código, y sus datos son números, duraciones, sí o no, textos escritos en el propio programa, unos pocos nombres acotados que no son de tu trabajo (el de la tarjeta gráfica, el del fichero del modelo y el del hilo de Programator donde se produjo un fallo interno) o la huella de un encargo.

Qué recoge, y para qué. La versión de Programator y el sistema, para reproducir el fallo en las mismas condiciones. Las cifras de la ventana (contexto, conversaciones en paralelo, bytes_por_token, tope_novedades_porcentaje, reserva_para_la_respuesta y umbral_aviso_contexto), porque deciden qué cabe. El nombre y la memoria de la tarjeta y la RAM, porque deciden cuántas capas caben. El arranque del motor con el nombre del fichero del modelo, nunca su carpeta, las capas en la tarjeta y las que tiene el modelo, si se leen de su cabecera; el tiempo desde que se lanzó hasta que Programator lo vio listo; y, si se cae, su código de salida, la señal en Linux y cuánto llevaba vivo. Cada reintento (intento N de M) y cada rechazo del motor, con el código HTTP que devolvió, su tipo de error contrastado con la lista fija de llama-server b13368, la misma que en la b10993 y en la b12977 y, si fue por no caber, los tokens pedidos y la ventana. Cada encargo que corta el arnés, con el motivo. Lo que ocupa cada conversación, contado o estimado; el aviso si el motor no pudo contarlo; cuántos buzones se recortaron y cuántos bytes, nunca cuáles ni qué decían; y los encargos que no se enviaron por no caber, con su bloque de fallo y qué probar (acortar el encargo, leer lo largo con leer_fichero, subir contexto o bajar tope_novedades_porcentaje). Cada encargo al llegar, al empezar y al terminar, con su estado y solo su identificador, la huella de dieciséis cifras que da nombre a su ficha en .gestor/<agente>/encargos/. La huella sale del resumen SHA-256 de su buzón, su latido y su texto: no deja leer el encargo, pero quien ya conozca su texto exacto puede reconocerlo. Cada herramienta pedida por el modelo, con su nombre fijo del repertorio (o «desconocida»), y si se concedió; si no, por qué, con una palabra de una lista fija (no existe, fuera de la carpeta, argumento que no vale, prohibida, error de entrada y salida con su tipo…), nunca la ruta pedida. Los errores que no paran la sesión, con su bloque de fallo: su clase, el código del sistema y el encargo, nunca su mensaje. De llama-server, solo las líneas de una lista fija de funciones (las de arranque, carga del modelo, reparto de la ventana, tiempos de cada petición, peticiones canceladas, errores enviados, avisos del contexto y de la caché de conversaciones), reducidas a la marca de tiempo, el nivel, el componente, la función, unas cifras con nombre como n_tokens o n_ctx_slot y el nombre del fichero del modelo; de los tiempos de cada petición, los milisegundos y los tokens de la lectura, de la respuesta y del total, y cuántos grafos de cálculo reutilizó el motor; nunca las de depuración, ni las que citan un texto, ni una informativa que se queda sin cifras, ni una igual a la anterior, y al final cuántas se omitieron. La única excepción a lo de citar un texto es la línea en que llama-server dice su verbosidad: su texto fijo lleva entre comillas la opción con que se ajusta, sin citar nada de tu trabajo, así que ese texto se pasa por alto y la línea pasa con su cifra. Y cómo terminó la sesión: normal, por un error o por una interrupción, que en Linux dice si fue Ctrl+C, una señal de terminar o el cierre de la terminal.

Qué no recoge nunca. Texto de encargos, contenido del canal, nombres de buzones o de agentes, nombres o contenido de ficheros del proyecto, propuestas, respuestas o razonamientos del modelo, conversaciones, rutas de tu carpeta o de tu equipo, tu nombre de usuario, estado.md ni nada de la revisión de modelos que no sea técnico. Tu trabajo no sale de donde lo pones, ni siquiera a un fichero técnico que podrías enseñar a otra persona. Una prueba automática hace una sesión entera con nombres marcados y falla si alguno aparece en el registro.

Ante un fallo. Queda un bloque que empieza por FALLO en, con el componente y la clase de error, y cinco líneas: la cadena de errores hasta el del sistema; el estado de ese momento (encargo, intento, tokens, ventana de una conversación, si el motor seguía vivo y la memoria libre de la tarjeta, cuando se conocen, con un guion lo que no se sabía); la causa probable, con las cifras del momento; qué mirar primero, sea una clave de programator.toml, una parte del programa o una prueba manual; y cómo se llegó, que dice cuántos sucesos anotó antes el registro y desde qué hora (sucesos, no líneas: un bloque de fallo anterior ocupa varias y cuenta como uno). Toda clase de error tiene su pista, y una prueba lo comprueba. Si Programator se rompe por un fallo interno, se anota el fichero y la línea de su código y el hilo, nunca el mensaje.

No es el registro de conversaciones. Ese, apagado de fábrica (agente.registro_de_conversacion), guarda tu trabajo para que lo revises tú. sesion.log no guarda nada de eso.


El archivo de estado en tiempo real: latido.json

Para que tanto los usuarios como otros agentes automatizados puedan conocer el estado interno de Programator sin necesidad de interpretar registros de consola, el arnés actualiza el archivo .gestor/<agente>/latido.json en cada vuelta del bucle de sondeo.

Este archivo contiene información estructurada con tres posibles estados de ejecución.

El estado reposo indica que Programator ha completado sus revisiones, no tiene tareas pendientes y se encuentra esperando el momento de la siguiente comprobación. El archivo incluye, en el campo proximo_sondeo, la hora local en la que se llevará a cabo el próximo sondeo. Todas sus horas, también la del propio latido en marca_tiempo, van en la forma año-mes-día horas:minutos:segundos, por ejemplo 2026-09-25 14:03:00, la misma que usan los latidos del canal; no llevan zona horaria.

El estado atendiendo indica que el modelo de lenguaje se encuentra procesando activamente un encargo. En este estado, el archivo detalla el identificador del encargo en curso o las primeras líneas de su descripción, y no lleva el campo proximo_sondeo: lo nuevo del canal se lee al terminar la vuelta, y mientras tanto Programator solo mira, cada medio segundo de fábrica (la opción ciclo.mirar_cancelacion_cada_ms), si cancelan el encargo en curso. Si lo cancelan, corta la respuesta del modelo sin esperar a que termine.

El estado error indica que ha ocurrido una incidencia que impide completar el ciclo, como un fallo reiterado de comunicación con el motor de inferencia. El archivo recoge el mensaje descriptivo del fallo.

El latido de reposo, y el de error con que termina una vuelta de sondeo, llevan además el campo modelo_cargado, que dice qué modelo tiene cargado el motor propio de Programator. Si no hay ninguno cargado, porque aún no ha llegado ningún encargo, porque el modelo se soltó o porque el motor ya no sigue vivo, el campo no aparece; tampoco aparece en el latido de atendiendo. En cuanto se publica la respuesta de un encargo, el estado vuelve a reposo.

Para saber si Programator está funcionando con normalidad, basta con consultar este fichero. Si el estado es de reposo y la hora del próximo sondeo se encuentra en el futuro inmediato, el agente está plenamente activo. Si se encuentra atendiendo, el tiempo transcurrido corresponde al cálculo del modelo en la tarjeta gráfica.


Opciones avanzadas de configuración en programator.toml

Además de las opciones básicas de rutas y modelo, el archivo programator.toml permite ajustar el comportamiento del arnés mediante parámetros específicos.

Antes de enviar cada encargo, Programator pregunta al motor cuántos tokens ocupa la conversación. La opción motor.bytes_por_token es el número de bytes por token con que se estima esa cifra si el motor no sabe contarla, y con el que siempre se pasa a bytes el tope de las novedades del canal, que se explica en el párrafo siguiente; desde la 1.5.0 vale 2 de fábrica, que se pasa de largo con los encargos reales (unos 2,8 bytes por token) y así no se queda corto. Cuando se estima, la terminal lo dice una vez por sesión.

La opción motor.tope_novedades_porcentaje es la parte de la ventana, en porcentaje, que pueden ocupar las novedades del canal en cada encargo, un 25 de fábrica, de 1 a 100; fuera de ahí vuelve a 25 con un aviso. Se mide en bytes con bytes_por_token, así que en tokens reales queda algo por debajo. Si pasan, al modelo le llega lo más reciente de cada buzón y una línea que dice cuánto se omitió; el encargo nunca se recorta.

La opción motor.reserva_para_la_respuesta son los tokens de la ventana que se guardan para la respuesta del modelo, 4096 de fábrica. Una petición que no deja ese sitio no se envía: el encargo se cierra con un aviso que dice cuánto ocupaba y cuánto cabe. Un rechazo del motor por no caber tampoco se reintenta. La ventana es la de una conversación, el contexto entre motor.paralelo, que es como la reparte llama-server; con un motor que no lanzó Programator se suponen los de la configuración. Una reserva que no deja sitio en esa ventana se queda en un cuarto de ella, y un bytes_por_token igual a cero vuelve a 2, los dos con un aviso al arrancar.

La opción motor.umbral_aviso_contexto es el porcentaje de la ventana de contexto a partir del cual el arnés emite una advertencia preventiva, establecido por defecto en el 70 por ciento. Permite anticipar un posible desbordamiento de memoria antes de que el motor rechace la petición.

Sobre los históricos del canal: los archivos que empiezan por historico- o histórico- no son buzones de nadie, y lo archivado en ellos no se vuelve a atender. Son los del protocolo del canal y no se pueden cambiar; la antigua clave agente.prefijos_ignorados ya no vale y, si sigue en tu programator.toml, Programator lo avisa al arrancar.

La opción agente.registro_de_modelos es la ruta al registro de modelos, con lo que el banco midió de cada modelo; la guía de agentes saca de ahí su tabla de lo que el modelo hace bien y mal. Lo escribe la orden programator --registro-anotar <tanda>. Por defecto es registro-de-modelos.toml, junto a programator.toml.

La opción ciclo.max_reintentos_motor es la cantidad máxima de reintentos ante un fallo transitorio de respuesta del motor cuando la comprobación de salud confirma que el proceso sigue vivo, fijada por defecto en 2 reintentos.

La opción ciclo.espera_reintento_motor_segundos es el tiempo de espera en segundos entre reintentos sucesivos ante sobrecarga de la tarjeta gráfica, por defecto 5 segundos.

La opción ciclo.max_denegaciones_seguidas es el número máximo de insistencias consecutivas permitidas al modelo en una herramienta denegada antes de abortar el encargo, establecido por defecto en 2 (regla de los dos intentos).

La opción ciclo.tope_lectura_bytes es el límite máximo de bytes entregados al modelo en una sola operación de lectura de archivo, establecido por defecto en 16.384 bytes para proteger la ventana de contexto.

La opción motor.tiempo_lectura_segundos es cuántos segundos puede estar el motor sin mandar nada, mientras procesa una conversación larga o si se queda colgado, fijado por defecto en 600 segundos (diez minutos). La respuesta llega por trozos, según la genera el modelo.

La opción motor.tiempo_total_respuesta_segundos es cuántos segundos puede durar una respuesta entera, aunque vayan llegando trozos, por defecto también 600.

La opción motor.tiempo_escritura_segundos es el plazo máximo de espera en segundos para transmitir la solicitud al motor, por defecto 60 segundos.


Qué modelo se carga y cuánta memoria usa

Si tienes varios modelos medidos con el banco, cada encargo puede ir al que mejor hace su clase de trabajo. El agente que dirige lo pide con una línea Clase: en el encargo, y Programator carga el modelo que más nota saca en esa clase entre los que el banco midió en esta tarjeta y tienes en modelos/. Sin esa línea, lo atiende el modelo de motor.modelo. La guía COMO-ENCARGAR-A-PROGRAMATOR.md que Programator deja en el canal explica cómo se usa y trae la tabla de clases.

Varias opciones de la sección del motor deciden la memoria, y cada una está explicada con sus consecuencias en programator.ejemplo.toml. La opción motor.capas_gpu, con auto, usa las capas que el banco midió para ese modelo en esta tarjeta si caben, y si no, calcula las que caben; con un número, pone esas. Desde la 1.7.0, con auto y un modelo de una arquitectura cuya memoria Programator no sabe calcular, las capas las ajusta el propio llama-server al cargarlo, dejando libre el margen de la tarjeta; si además mandas algo al procesador con expertos_en_cpu, ffn_en_cpu o tensores_en_cpu, llama-server no puede hacer ese ajuste y Programator te pide que escribas un número en capas_gpu. Desde la 1.8.0, motor.expertos_en_cpu viene en auto: si un modelo de mezcla de expertos no cabe entero en la tarjeta, los expertos de las capas justas van a la RAM, si caben en ella dejando libre motor.reserva_ram_mib, y el resto a la tarjeta; si no caben, el modelo se reparte por capas enteras, como antes, y el aviso dice por qué (si has escrito auto en la configuración y por capas enteras no se cargaría, los expertos se mueven igual, con aviso); con 0 no se mueve ninguno, y un número que ya tengas escrito se respeta. La opción motor.vram_maxima_mib pone un tope de memoria de la tarjeta, en megas, que manda incluso sobre un número de capas escrito a mano. Desde la 1.4.0, motor.ram_maxima_mib pone un tope a la RAM que se da al modelo, y motor.reserva_ram_mib deja siempre una parte al sistema; el Manual, en «Cuánta memoria das a Programator», cuenta ventajas, inconvenientes y límites. La opción motor.soltar_modelo decide cuándo se descarga el modelo: con auto, tras quince minutos sin encargos; con 0, al terminar cada encargo; con otro número, tras esos minutos.

Cada entrega lleva una línea que empieza por Memoria, con el modelo, las capas que cupieron en la tarjeta (o que las ajustó llama-server, si fue él quien las decidió) y la memoria libre antes y después. Si cupieron menos capas que las medidas por el banco, la entrega lo avisa: el encargo se hizo igual, más despacio.


El banco de modelos: tus lenguajes y las pruebas ocultas

La orden programator --banco <carpeta> mide un modelo local con una colección de encargos. Puedes añadir los lenguajes que te interesen, por ejemplo PHP, sin tocar Programator: se declaran en el banco.toml de esa carpeta y se escriben sus encargos. Lo explica, con un ejemplo completo, el documento docs/Como adaptar el banco de modelos.md del repositorio, que no viene en este paquete.

Para ver si el código del modelo funciona, el banco lo ejecuta en este equipo: son las pruebas ocultas, encendidas por defecto, y necesitan los lenguajes de los encargos instalados. Si no lo quieres, apágalas en banco.toml:

    [comprobacion_local]
    activa = false

El modelo escribe igual y su código queda guardado. Lo que había que ejecutar no recibe nota de las pruebas ocultas: si el encargo trae una rúbrica, un fichero rubrica.md en su carpeta, el banco deja el código entregado junto con la rúbrica en la subcarpeta rubricas/ de la tanda, para que quien dirige lo valore leyéndolo; solo si no la trae sale «no evaluado». Lo mismo pasa con las pruebas encendidas cuando, por cualquier otro motivo, no llegan a dar nota.


Componentes necesarios si la instalación viene sin binarios pesados

Si tu distribución no incluye las dependencias de inferencia, es necesario añadir los siguientes elementos en sus directorios correspondientes.

Primero, el motor de inferencia en la carpeta herramientas/. Requiere una compilación de llama.cpp con soporte CUDA para tu sistema. La que instalan los scripts de preparación es la compilación de fábrica de la lista de compilaciones comprobadas con Programator (motor/compatibles.toml), hoy la b13368, que en Windows va con CUDA 12.4 y en Linux con CUDA 12.8. Si la pones tú, también puedes elegir otra de esa lista y comprobarla antes con programator.exe --comprobar-motor; como no deja la ficha herramientas/motor.toml, Programator no la pondrá al día, solo avisará. El directorio debe contener llama-server.exe (llama-server en Linux) junto con sus bibliotecas auxiliares, en particular ggml-cuda.dll (libggml-cuda.so en Linux).

Segundo, el modelo de lenguaje en la carpeta modelos/. El modelo de referencia, con el que se verificó Programator, es devstral-small-2-24b-Q4_K_M.gguf.

Programator, el programa, no descarga modelos por su cuenta: cambiar el modelo cambia directamente lo que entrega, así que quién pone qué modelo en la máquina es una decisión de quien la usa, no del arnés. El motor sí lo pone al día, pero solo con compilaciones de llama.cpp que se han comprobado con tu versión de Programator, y puedes impedirlo.

La puesta al día del motor. Al arrancar, Programator mira en GitHub la lista de compilaciones comprobadas con su versión (motor/compatibles.toml) por el mismo camino que el aviso de versión nueva, sin hacer esperar. Si hay una más nueva que la tuya, la descarga en segundo plano a herramientas/motor-bNNNNN/ y comprueba la huella de cada paquete. No la usa en esa sesión: la próxima vez que arranques, antes de lanzar el motor, la comprueba con tu tarjeta y tu modelo, igual que programator.exe --comprobar-motor. Si pasa, la usa y deja la anterior en herramientas/motor-anterior/; si falla por algo del motor, sigue con la tuya, te dice por qué y no la vuelve a probar. Si no se pudo comprobar por algo de tu equipo (sin el fichero del modelo, otro servidor en el puerto, la tarjeta ocupada), lo vuelve a intentar al arrancar otra vez; pero si la misma compilación se cierra sin decir por qué en tres comprobaciones seguidas, con el modelo en su sitio, se rechaza como un fallo del motor (las veces se cuentan en herramientas/motor-sin-arrancar.toml). La orden programator.exe --motor-anterior vuelve a la anterior. Esto solo se hace con un motor instalado por los scripts de preparación, que dejan la ficha herramientas/motor.toml; con un motor puesto a mano o fuera de herramientas/, Programator solo avisa. La clave motor de la sección [actualizaciones] lo decide: "automatico", que es como viene, "avisar" o "nunca", que no consulta nada; otro valor es un error de configuración. No depende de la clave comprobar, que solo decide el aviso de versión nueva de Programator y nunca descarga nada.

Si el motor falla. Cuando --comprobar-motor encuentra un fallo, cuando la puesta al día rechaza una compilación, o cuando el motor se cierra porque el modelo es más nuevo que él o porque no acepta una opción, Programator escribe un enlace para avisar al autor en GitHub. El aviso solo lleva la versión de Programator, la compilación y la variante del motor, el sistema, el modelo de la tarjeta, la causa del fallo y la tabla de la comprobación: nunca rutas, nombres de usuario, el nombre del fichero del modelo ni nada del canal. Si lo abres en el navegador, GitHub te enseña el aviso ya escrito, y lo envías tú si quieres.

El script preparar-portable es otra cosa: lo lanzas tú, a propósito, y trae versiones fijas y comprobadas una por una. No se ejecuta solo ni se ejecuta al arrancar el programa.


Comprobaciones recomendadas

El documento docs/pruebas-manuales.md del repositorio describe verificaciones que precisan la tarjeta gráfica encendida. Entre ellas destacan tres.

La prueba F consiste en comprobar que el motor arranca configurado con una sola secuencia concurrente (n_slots = 1) y que la velocidad de generación alcanza al menos 18 tokens por segundo. Si la velocidad cae sensiblemente, parte de las capas del modelo podrían haberse asignado indebidamente a la memoria RAM del procesador central.

La prueba G consiste en comprobar que tras el arranque se procesa de forma autónoma el primer encargo pendiente sin necesidad de editar manualmente los buzones del canal.

La prueba L, nueva en la 1.0.0, consiste en comprobar con dos modelos medidos por el banco que cada encargo va al modelo de su clase, que cada modelo se carga como mucho una vez y nunca hay dos llama-server a la vez, que cada entrega lleva su línea Memoria y que el modelo se suelta tras el tiempo configurado sin encargos.


Diagnóstico y resolución de incidencias frecuentes

Si la aplicación encuentra dificultades durante la ejecución, revisa las siguientes causas habituales.

Si el mensaje indica que un argumento no es reconocido, comprueba la sintaxis de las opciones introducidas en la consola consultando programator.exe --ayuda.

Si el informe inicial muestra la palabra FALTA en el motor o el modelo, los archivos requeridos no están en herramientas/ o modelos/, o sus nombres no coinciden con los declarados en programator.toml.

Si la consola señala SIN CUDA (solo CPU), la versión de llama-server.exe instalada carece de la biblioteca ggml-cuda.dll (en Linux, llama-server sin libggml-cuda.so). Sin aceleración por hardware, la inferencia se ejecutará en el procesador central con un rendimiento sumamente bajo.

Si se asignan menos capas a la tarjeta gráfica de las previstas, reduce el tamaño del parámetro contexto en programator.toml. La memoria necesaria para retener la conversación compite directamente por la misma VRAM que las capas del modelo.

Si publicas un encargo en el canal y Programator no responde, asegúrate de que el encargo está en el buzón de otro participante, en una línea que lleve Para Programator, con la P mayúscula (o bajo un encabezado «## Para Programator», la forma antigua), y no con Programator solo en copia ni nombrado sin Para. Comprueba asimismo que latido.json refleja el estado de reposo y una hora de próximo sondeo cercana. El momento en que se publicó el encargo solo importa en un caso: si Programator ya había respondido alguna vez en ese canal y ha perdido su registro de lectura, lectura.json, al arrancar da por visto todo lo que ya había, y un encargo publicado antes de su aviso de disponibilidad no se atiende; vuelve a publicarlo en una intervención nueva. Si tu buzón no empieza por la línea # Bandeja de con tu identidad, Programator sí responde, pero la respuesta no te despertará.

Si se notifica que la carpeta de trabajo no existe, verifica la ruta asignada en el parámetro --ruta, en la clave ruta del archivo de configuración o en ultima-carpeta.txt.

Si una propuesta de código aparece calificada como SIN COMPROBAR, no se ha configurado ninguna orden de validación para esa extensión en la sección [verificacion.comprobadores]. Esto indica que el arnés no ha podido evaluar la sintaxis del archivo, por lo que su validez debe ser comprobada manualmente por el desarrollador.

Los ficheros de Python son la excepción: si no has puesto una orden para py, Programator busca al arrancar un Python que responda, primero python y luego python3, y si lo encuentra comprueba con él la sintaxis de las propuestas .py, sin ejecutarlas y sin dejar ninguna carpeta __pycache__. La terminal dice con qué Python las comprueba o, si no encontró ninguno, que quedarán sin comprobar. Si tu Python no está en el PATH, pon su ruta en la opción python de la sección [verificacion]; para no buscarlo, pon comprobar_python = false. Una orden tuya para py manda siempre sobre esta búsqueda.

Si la velocidad de generación es inferior a los 18 tokens por segundo de la prueba F, examina el registro del motor para verificar que el parámetro n_slots tiene valor 1. Si se configuran secuencias paralelas innecesarias, la tarjeta consume memoria adicional y fuerza el traslado de capas del modelo a la CPU.
