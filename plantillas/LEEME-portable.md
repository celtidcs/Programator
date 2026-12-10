Programator — Guía de puesta en marcha

Esta carpeta contiene todo lo necesario para ejecutar Programator. La aplicación es totalmente portable y no requiere instalador: basta con copiar el directorio completo en la ubicación deseada del sistema y ejecutarlo desde allí.


Contenido de la carpeta

El fichero programator.exe es el ejecutable del arnés; en el paquete de Linux se llama programator, sin extensión. Es el único binario que se inicia directamente.

El fichero programator.ejemplo.toml es una plantilla comentada con todas las opciones disponibles y sus valores por defecto.

El fichero programator.toml es el archivo local de configuración, con las rutas y parámetros propios de tu equipo. No viene en el paquete: lo crea el script preparar-portable a partir de programator.ejemplo.toml si todavía no existe, y si ya existe no lo toca. También puedes crearlo tú copiando el ejemplo.

Los scripts preparar-portable.ps1, en el paquete de Windows, y preparar-portable.sh, en el de Linux, descargan el motor y el modelo, como se explica más abajo.

El fichero programator.ico es el icono distintivo de la aplicación. Solo viene en el paquete de Windows.

El fichero ultima-carpeta.txt es un registro automático con la última carpeta de trabajo utilizada, generado por el propio arnés. No viene en el paquete: aparece tras la primera ejecución.

Los ficheros INSTALACION.md y DEFECTOS-CONOCIDOS.md son la guía de instalación paso a paso y la lista de defectos conocidos. Las comprobaciones que requieren hardware real y no pueden automatizarse en la suite de pruebas no vienen en el paquete: están en el repositorio, en el documento docs/pruebas-manuales.md.

El fichero LICENSE es la licencia de Programator.

La carpeta plantillas/ contiene los documentos y guías que el arnés instala o publica dinámicamente en el proyecto donde trabaje.

La carpeta banco/ trae los encargos del banco de modelos, en banco/encargos/, y su configuración, banco/banco.toml, para medir un modelo en esta máquina.

La carpeta vigilante/ trae gestor-vigilante (gestor-vigilante.exe en Windows), el vigilante del canal de Gestor Agentes, con su licencia en Licencia.txt y su propio LEEME.txt. Es un programa de terceros, con licencia GPL-3.0-or-later. Programator lo copia al proyecto en el que trabaja si allí no hay ninguno, como se cuenta más abajo.

La carpeta herramientas/ es el directorio donde reside el motor, llama-server.exe en Windows y llama-server en Linux, junto a sus bibliotecas de enlace dinámico.

La carpeta modelos/ es el directorio destinado a alojar los modelos cuantizados en formato GGUF.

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

    Programator 1.5.0 — asistente de código local en segundo plano

    GPU:                <tarjeta> · <memoria libre> libres de <memoria total>
    RAM:                <memoria disponible> disponibles de <memoria total> · sin tope para el modelo
    Motor:              llama-server con CUDA, en <ruta del motor>
    Modelo:             <fichero del modelo> · <capas> capas · <tamaño>
    Encaje:             en <tarjeta> (<memoria libre> libres) caben <n> de <capas> capas (piden <memoria>); las <resto> restantes irán por CPU y el ciclo será más lento; se pedirán <n> capas
    Carpeta de trabajo: NO FIJA (elige la carpeta de trabajo en la ventana emergente)
    Modelos disponibles en <carpeta de modelos> para <tarjeta>, contando la tarjeta entera libre (la línea Encaje del arranque cuenta la memoria libre de ahora):
    - <fichero>: cabe entero; atiende <clases que le dio el banco>

La línea Encaje cambia de redacción según el caso: si caben todas las capas, si solo cabe una parte, si no cabe ni una capa, si no se pudo calcular, si usa las capas que el banco midió para ese modelo en esta tarjeta o si las capas las fija capas_gpu. Si el ciclo no va a atender ningún encargo con el modelo de la configuración, porque contando con la tarjeta entera no le cabe lo bastante, la línea no promete ninguna carga y un aviso justo antes dice por qué y qué puedes hacer. La línea Carpeta de trabajo dice la carpeta fijada en la configuración o, si no hay ninguna, cómo se elegirá. La línea RAM dice la memoria del equipo que queda disponible y, si has puesto un tope con motor.ram_maxima_mib, cuál es. En la lista de modelos disponibles, sin ese tope, un modelo cuenta como que cabe si al menos tres cuartas partes de sus capas entran en la tarjeta; si no, la línea dice cuántas entran y cuántas harían falta. Con el tope, la línea dice cuántas capas van a la tarjeta y cuántos megas a la RAM, o que no cabe porque necesitaría más RAM de la que le das.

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

Las propuestas se prueban sin tocar el proyecto. Con preparar: seguido del nombre de la propuesta, en y la ruta donde iría, Programator copia el proyecto a .gestor/programator/preparacion, pone la propuesta en su sitio, baja las dependencias con las órdenes previas de la sección [preparacion] y ejecuta allí las demás aisladas: con integridad baja y un Job en Windows, y sin red en Linux. Contesta con lo que pasó en cada orden y lo que cambiaría. En Ubuntu 24.04 y posteriores, hace falta la clave envoltorio para aislar con bwrap, y el ejemplo trae cómo: sin ella no se lanza ninguna orden.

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

Qué recoge, y para qué. La versión de Programator y el sistema, para reproducir el fallo en las mismas condiciones. Las cifras de la ventana (contexto, conversaciones en paralelo, bytes_por_token, tope_novedades_porcentaje, reserva_para_la_respuesta y umbral_aviso_contexto), porque deciden qué cabe. El nombre y la memoria de la tarjeta y la RAM, porque deciden cuántas capas caben. El arranque del motor con el nombre del fichero del modelo, nunca su carpeta, las capas en la tarjeta y las que tiene el modelo, si se leen de su cabecera; el tiempo desde que se lanzó hasta que Programator lo vio listo; y, si se cae, su código de salida, la señal en Linux y cuánto llevaba vivo. Cada reintento (intento N de M) y cada rechazo del motor, con el código HTTP que devolvió, su tipo de error contrastado con la lista fija de llama-server b12977, la misma que en la b10993 y, si fue por no caber, los tokens pedidos y la ventana. Cada encargo que corta el arnés, con el motivo. Lo que ocupa cada conversación, contado o estimado; el aviso si el motor no pudo contarlo; cuántos buzones se recortaron y cuántos bytes, nunca cuáles ni qué decían; y los encargos que no se enviaron por no caber, con su bloque de fallo y qué probar (acortar el encargo, leer lo largo con leer_fichero, subir contexto o bajar tope_novedades_porcentaje). Cada encargo al llegar, al empezar y al terminar, con su estado y solo su identificador, la huella de dieciséis cifras que da nombre a su ficha en .gestor/<agente>/encargos/. La huella sale del resumen SHA-256 de su buzón, su latido y su texto: no deja leer el encargo, pero quien ya conozca su texto exacto puede reconocerlo. Cada herramienta pedida por el modelo, con su nombre fijo del repertorio (o «desconocida»), y si se concedió; si no, por qué, con una palabra de una lista fija (no existe, fuera de la carpeta, argumento que no vale, prohibida, error de entrada y salida con su tipo…), nunca la ruta pedida. Los errores que no paran la sesión, con su bloque de fallo: su clase, el código del sistema y el encargo, nunca su mensaje. De llama-server, solo las líneas de una lista fija de funciones (las de arranque, carga del modelo, reparto de la ventana, tiempos de cada petición, peticiones canceladas, errores enviados, avisos del contexto y de la caché de conversaciones), reducidas a la marca de tiempo, el nivel, el componente, la función, unas cifras con nombre como n_tokens o n_ctx_slot y el nombre del fichero del modelo; de los tiempos de cada petición, los milisegundos y los tokens de la lectura, de la respuesta y del total, y cuántos grafos de cálculo reutilizó el motor; nunca las de depuración, ni las que citan un texto, ni una informativa que se queda sin cifras, ni una igual a la anterior, y al final cuántas se omitieron. Y cómo terminó la sesión: normal, por un error o por Ctrl+C.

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

Varias opciones de la sección del motor deciden la memoria, y cada una está explicada con sus consecuencias en programator.ejemplo.toml. La opción motor.capas_gpu, con auto, usa las capas que el banco midió para ese modelo en esta tarjeta si caben, y si no, calcula las que caben; con un número, pone esas. La opción motor.vram_maxima_mib pone un tope de memoria de la tarjeta, en megas, que manda incluso sobre un número de capas escrito a mano. Desde la 1.4.0, motor.ram_maxima_mib pone un tope a la RAM que se da al modelo, y motor.reserva_ram_mib deja siempre una parte al sistema; el Manual, en «Cuánta memoria das a Programator», cuenta ventajas, inconvenientes y límites. La opción motor.soltar_modelo decide cuándo se descarga el modelo: con auto, tras quince minutos sin encargos; con 0, al terminar cada encargo; con otro número, tras esos minutos.

Cada entrega lleva una línea que empieza por Memoria, con el modelo, las capas que cupieron en la tarjeta y la memoria libre antes y después. Si cupieron menos capas que las medidas por el banco, la entrega lo avisa: el encargo se hizo igual, más despacio.


El banco de modelos: tus lenguajes y las pruebas ocultas

La orden programator --banco <carpeta> mide un modelo local con una colección de encargos. Puedes añadir los lenguajes que te interesen, por ejemplo PHP, sin tocar Programator: se declaran en el banco.toml de esa carpeta y se escriben sus encargos. Lo explica, con un ejemplo completo, el documento docs/Como adaptar el banco de modelos.md del repositorio, que no viene en este paquete.

Para ver si el código del modelo funciona, el banco lo ejecuta en este equipo: son las pruebas ocultas, encendidas por defecto, y necesitan los lenguajes de los encargos instalados. Si no lo quieres, apágalas en banco.toml:

    [comprobacion_local]
    activa = false

El modelo escribe igual y su código queda guardado. Lo que había que ejecutar no recibe nota de las pruebas ocultas: si el encargo trae una rúbrica, un fichero rubrica.md en su carpeta, el banco deja el código entregado junto con la rúbrica en la subcarpeta rubricas/ de la tanda, para que quien dirige lo valore leyéndolo; solo si no la trae sale «no evaluado». Lo mismo pasa con las pruebas encendidas cuando, por cualquier otro motivo, no llegan a dar nota.


Componentes necesarios si la instalación viene sin binarios pesados

Si tu distribución no incluye las dependencias de inferencia, es necesario añadir los siguientes elementos en sus directorios correspondientes.

Primero, el motor de inferencia en la carpeta herramientas/. Requiere una compilación de llama.cpp con soporte CUDA para tu sistema. La que instalan los scripts de preparación es la compilación de fábrica de la lista de compilaciones comprobadas con Programator (motor/compatibles.toml), hoy la b12977, que en Windows va con CUDA 12.4 y en Linux con CUDA 12.8. Si la pones tú, también puedes elegir otra de esa lista y comprobarla antes con programator.exe --comprobar-motor; como no deja la ficha herramientas/motor.toml, Programator no la pondrá al día, solo avisará. El directorio debe contener llama-server.exe (llama-server en Linux) junto con sus bibliotecas auxiliares, en particular ggml-cuda.dll (libggml-cuda.so en Linux).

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
