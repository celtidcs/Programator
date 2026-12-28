Pruebas manuales de Programator

Estas pruebas cubren lo que cargo test no puede: un diálogo nativo que necesita a una persona delante, y (más adelante) un modelo real cargado en GPU. No forman parte de cargo test.


Antes de empezar

Primero, necesitas el binario llama-server.exe y el fichero .gguf del modelo descargados en tu máquina. Solo hacen falta para las pruebas de la sección «Pendientes (requieren GPU)»; las pruebas A, B y C de aquí abajo no requieren GPU.

Segundo, copia programator.ejemplo.toml a programator.toml, en la misma carpeta que programator.exe. Sin este fichero, Programator no arranca: falla nombrando la ruta que buscó. Como mínimo tienes que rellenar «[motor] modelo = "..."» con la ruta a tu .gguf; el resto de campos ya trae valores razonables por defecto, comentados uno a uno en el propio fichero de ejemplo.

Tercero, un aviso sobre la carpeta de trabajo: si «[carpeta] ruta» falta en tu programator.toml, al arrancar Programator se abre un diálogo nativo de Windows pidiendo que elijas una carpeta, y el programa se queda esperando ahí hasta que eliges una o cancelas. Así ocurre con «[carpeta] preguntar_siempre = true», que es el valor de fábrica; con false, va sin preguntar a la última carpeta en la que se trabajó, si la recuerda. Para las pruebas de sondeo (Prueba C) conviene fijar ruta de antemano y así no repetir el diálogo cada vez que reinicias el programa.


Qué prueba hoy el binario, y qué no (léelo antes de seguir)

Tal como queda en la versión actual, programator.exe carga la configuración, informa siempre al arrancar de la GPU vista, la RAM, el motor, el modelo, el encaje calculado y los modelos disponibles, avisa de los modelos útiles del registro que faltan en la carpeta de modelos y, tras la lista de modelos, dice si hay en GitHub una versión más nueva, resuelve la carpeta de trabajo, instala sus instrucciones (PROGRAMATOR.md) si hacen falta, crea .gestor/canal/ si no existe y entra en un bucle que sondea el canal y atiende los encargos. Al arrancar no lanza llama-server ni carga ningún modelo: lo hace al atender el primer encargo que lo necesita. Las Pruebas A, B, C y D de más abajo se pueden ejecutar sin GPU (los tres primeros pasos de la D no requieren GPU ni modelo). La sección «Pendientes (requieren GPU)» y las pruebas de la E en adelante documentan las que necesitan motor y modelo reales o una máquina de pruebas, para que no se pierda su criterio de aceptación.


Prueba A — arranque, normas de la casa y estructura del canal

Primero, crea una carpeta vacía cualquiera para usar como carpeta de trabajo de prueba. Después, en tu programator.toml, pon «[carpeta] ruta = "<ruta a esa carpeta>"». A continuación, ejecuta programator.exe.

La señal de éxito es que en la consola aparece «Carpeta de trabajo: <tu ruta> — fijada en programator.toml» y, justo debajo, «Instaladas las instrucciones del proyecto en <tu ruta>\.gestor\programator\PROGRAMATOR.md». Esta segunda línea solo sale la primera vez; si vuelves a arrancar Programator sobre la misma carpeta, no debe repetirse.

Comprueba entonces que la carpeta tiene ahora un fichero .gestor/programator/PROGRAMATOR.md, compuesto a partir de plantillas/instrucciones-del-proyecto.md, y que se ha creado <carpeta>/.gestor/canal/. Por último, para el programa con Ctrl+C en la consola.


Prueba B — el diálogo de carpeta cuando falta la configuración

Primero, quita o comenta «[carpeta] ruta» en programator.toml. Después, ejecuta programator.exe. La señal de éxito es que se abre un diálogo nativo titulado «Elige la carpeta de trabajo de Programator». Elige una carpeta cualquiera: el programa continúa igual que en la Prueba A.

Luego repite la prueba, pero cancela el diálogo en vez de elegir una carpeta. La señal de éxito es que el programa termina de inmediato con un mensaje en la consola que dice «Programator no pudo arrancar:» y dice que se cerró la ventana sin elegir la carpeta de trabajo, sin llamarlo configuración inválida, con las tres salidas (elegirla al volver a arrancar, la opción --ruta o la clave ruta de la sección carpeta), y que su código de salida es distinto de cero (se ve con echo $LASTEXITCODE en PowerShell tras ejecutarlo).


Prueba C — el sondeo detecta novedades, incluidas las subcarpetas

Primero, para agilizar la prueba, pon «[ciclo] intervalo_segundos = 5» en tu programator.toml; así no esperas los 30 segundos por defecto, y al terminar quita la línea. Después, ejecuta Programator sobre la carpeta de pruebas de la Prueba A. Con el programa corriendo, añade un fichero directamente dentro de <carpeta>/.gestor/canal/, por ejemplo codex.md. La señal de éxito es que en menos de un intervalo aparece en la consola «Novedades en el canal: atendiendo…».

Repite añadiendo un fichero dentro de una subcarpeta del canal, por ejemplo .gestor/canal/msg/001.md (créala si no existe): también debe aparecer el aviso. El canal real que se comprobó en uso es plano, sin subcarpetas, pero Programator baja a ellas para no quedarse dormido en un proyecto que sí organice así su canal. Repite después borrando ese mismo fichero: también debe detectarse. Cuando termines, para el programa con Ctrl+C.


Prueba D — la ayuda, la versión, un argumento inventado y el diagnóstico

La línea de órdenes admite más formas, todas listadas en --ayuda; esta prueba cubre cuatro: --ayuda, --version, un argumento inventado y --diagnostico, en ese orden. Las tres primeras comprobaciones no requieren GPU ni modelo; la de --diagnostico con el informe completo sí necesita la carpeta portable/ montada con llama-server y el Devstral real configurados, porque es la única forma de ver el encaje calculado contra hardware de verdad.

Antes de nada, recompila y actualiza el binario de portable/. Ejecuta cargo build --release desde la raíz del paquete y copia target/release/programator.exe sobre portable/programator.exe. Sin este paso estarías probando el binario que hubiera allí de antes, sin poder distinguir si falló la versión nueva o si ejecutaste el binario viejo.

Primero, pide la ayuda, y por separado su forma corta:

    programator.exe --ayuda
    programator.exe -h

La señal de éxito es que en la consola sale un texto que empieza por «Programator» seguido del número de la versión que estás probando, como «Programator 1.8.0 — arnés que convierte...», incluye las formas de uso, entre ellas --ayuda, --version, --diagnostico y la invocación sin argumentos, y termina limpiamente, sin arrancar ningún ciclo ni abrir el diálogo de carpeta. Las dos formas, --ayuda y -h, deben imprimir el mismo texto.

Segundo, pide la versión:

programator.exe --version

La señal de éxito es que la única línea que aparece es «Programator» seguido del número de la versión que estás probando, como «Programator 1.8.0», y el programa termina de inmediato.

Tercero, pásale un argumento inventado; cualquiera sirve:

programator.exe --pamplinas

La señal de éxito es que en la consola aparece exactamente este texto:

No entiendo «--pamplinas». Prueba «programator.exe --ayuda» para ver qué se le puede pedir a Programator.

Además, el programa no abre el diálogo de carpeta ni arranca el ciclo, y termina con código de salida 2 (se ve con echo $LASTEXITCODE en PowerShell tras ejecutarlo).

Cuarto, pide el diagnóstico, con programator.toml apuntando a la carpeta portable (el binario de llama-server con CUDA y el Devstral real en [motor]):

programator.exe --diagnostico

Qué tiene que verse: --diagnostico no abre ningún diálogo, tenga o no fijada «[carpeta] ruta» en el TOML. La consola imprime el informe completo directamente y nada de bucle detrás (el programa termina solo, sin esperar Ctrl+C). Antes del informe pueden salir los avisos de la configuración (claves retiradas, el Python con el que se comprobarán los .py) y la línea de la comprobación de versión en GitHub. El informe empieza por «Programator» con el número de la versión que estás probando y «— asistente de código local en segundo plano», y sigue con estas seis líneas, en este orden: «GPU:», «RAM:», «Motor:», «Modelo:», «Encaje:» y «Carpeta de trabajo:». Si se midió la GPU, debajo va la lista «Modelos disponibles en <carpeta de modelos> para <tarjeta>, contando la tarjeta entera libre (la línea Encaje del arranque cuenta la memoria libre de ahora):».

La línea «GPU:» lleva el nombre de la tarjeta y la VRAM libre y total en GiB.

La línea «Motor:» dice «llama-server con CUDA, en <ruta de «motor.binario» en el TOML>», y no «SIN CUDA»: la carpeta portable trae el motor compilado con ggml-cuda.dll.

La línea «Modelo:» nombra el fichero del Devstral, con «40 capas», y su peso en GiB.

La línea «Encaje:» lleva el aviso que redacta redactar_aviso, en src/motor/mensajes.rs. No es un texto fijo: si el modelo cabe entero dice algo del tipo «sus 40 capas caben en <GPU> (<libres> libres): piden <tanto> y van a la GPU»; si no cabe entero, dice cuántas de las 40 van a la GPU y cuántas se quedan en CPU; si el banco ya midió ese modelo en esta tarjeta con el mismo contexto y la misma caché, dice que usa las capas que midió el banco. Cuando el aviso no nombra ya la cifra, va seguido de «; se pedirán N capas», con las que de verdad se le pasarán a llama-server. Nunca 0 capas con VRAM de sobra ni más de 40 (41 contando la capa de salida aparte).

La línea «Carpeta de trabajo:» lleva la ruta fijada en el TOML o, si no la tiene, el texto «NO FIJA» con lo que se haría al arrancar de verdad: elegirla en la ventana emergente o, si «[carpeta] preguntar_siempre = false», usar la última carpeta guardada (con --diagnostico nunca se llega a abrir la ventana).

La lista de modelos disponibles tiene una línea por cada .gguf de la carpeta de modelos, con si cabe en la tarjeta y, si el banco lo midió, qué clases atiende.

Si el informe dice otra cosa (el motor sale SIN CUDA, el modelo no aparece con sus 40 capas, o el encaje no cuadra con lo de arriba), hay que parar y no dar la verificación por buena.


Prueba E — el peso real del modelo cuadra con el fichero, y el aviso de encaje es coherente

Requiere el Devstral real descargado en modelos/devstral-small-2-24b-Q4_K_M.gguf, el mismo nombre de fichero que fija programator.ejemplo.toml (ruta relativa a la raíz del paquete, la misma desde la que corre cargo test; no el GGUF de juguete de las pruebas automáticas), y una GPU dedicada en la máquina, así que no forma parte de la suite normal.

Primero, el peso. El fichero src/motor/gguf/mod.rs deja puesta, marcada #[ignore] igual que la sonda de motor::hardware, la prueba el_peso_del_devstral_real_cuadra_con_el_tamano_del_fichero. Esa prueba pesa modelos/devstral-small-2-24b-Q4_K_M.gguf con leer_modelo y comprueba que inicio_datos + fin_datos se queda a menos de una alineación por debajo del tamaño real del fichero. No exactamente igual: un escritor GGUF real rellena hasta la alineación también después del último tensor, así que sobran entre 1 y 31 bytes que la suma no cuenta. Ejecútala con:

cargo test --lib motor::gguf -- --ignored --nocapture el_peso_del_devstral_real_cuadra_con_el_tamano_del_fichero

La señal de éxito es «test result: ok» y, en la salida (visible gracias a --nocapture), una línea «inicio_datos + fin_datos = ... | tamaño del fichero = ...» con la suma igual o unos pocos bytes por debajo del tamaño del fichero (menos de 32, la alineación habitual). Si el assert! falla porque la diferencia es mayor o la suma supera al fichero, algún tamaño de la tabla de tipos (motor::tipos_tensor) está mal. Si el fichero no está en el equipo, la prueba lo dice por consola y pasa sin comprobar nada: no es una señal de éxito, es que no se pudo ejecutar.

Después, arranca programator.exe con ese modelo configurado en «[motor] modelo» y publica un encargo en el canal: llama-server no se lanza al arrancar, sino al atender el primer encargo. La señal de éxito es que, al atenderlo, la consola imprime una línea «Arrancando el motor — encaje: ...» antes de lanzar llama-server, y que el número de capas que menciona es coherente con las 40 que tiene Devstral («sus 40 capas caben en ...: piden ... y van a la GPU», «caben N de 40 capas», o un reparto parcial con menos de 41), nunca 0 con una GPU con VRAM de sobra ni un número mayor que 41. También es una degradación legítima, y no un fallo, que el aviso caiga a las 99 capas de siempre si no pudo medir la GPU o pesar el modelo: es un desenlace correcto, no una avería.


Pendientes (requieren GPU)

Las siguientes tres pruebas están documentadas para no perder el criterio de aceptación original. El ciclo que necesitan ya está encadenado (programator.exe arranca llama-server y llama al modelo desde la 0.3.0, y hoy lo arranca al atender el primer encargo, ver la sección de arriba): lo que falta no es código, es ejecutarlas con motor y modelo reales sobre una GPU dedicada. Repásalas antes de darlas por buenas si algo de lo descrito cambia.


Prueba pendiente 1: el motor arranca y responde

Primero, coloca llama-server.exe en herramientas/ y el .gguf del modelo en modelos/, y comprueba que tu programator.toml los referencia con esas rutas. Después, ejecuta programator.exe y publica un encargo en el canal, en una intervención con su línea «Para Programator: …». Programator no lanza llama-server al arrancar, sino al atender el primer encargo: hasta entonces no hay proceso llama-server ni el puerto responde, y eso no es un fallo.

Dónde mirar la salida: llama-server no escribe ningún fichero de registro propio. Todo lo que imprime sale en la misma consola donde corre Programator, mezclado con sus propios mensajes («Carpeta de trabajo: ...», «Novedades en el canal: ...»). Desde la 1.5.0, Programator deja además en .gestor/programator/sesion.log, dentro de la carpeta de trabajo, el registro técnico de la última sesión: lleva las líneas de llama-server que dicen cómo arrancó, cómo cargó el modelo y qué errores dio, reducidas a sus cifras, y nunca nada de tu trabajo. Si la consola ya se cerró, es lo primero que hay que abrir.

Señal de que el servidor está arriba, una vez publicado el encargo: el texto exacto que imprime llama-server al terminar de cargar varía entre versiones, así que no lo uses como única señal. La comprobación objetiva es que el puerto configurado (8080 por defecto) empiece a aceptar conexiones TCP. Desde otra consola, en PowerShell, ejecuta:

Test-NetConnection -ComputerName 127.0.0.1 -Port 8080

Debe devolver «TcpTestSucceeded : True». Como apoyo visual, comprueba también en el administrador de tareas que el proceso llama-server aparece y que la VRAM sube varios GB al cargar el modelo.

Para cerrar y comprobar que no queda huérfano: cierra Programator y comprueba en el administrador de tareas que el proceso llama-server ha desaparecido. También se puede comprobar en PowerShell con:

Get-Process llama-server -ErrorAction SilentlyContinue

Lee el aviso de más abajo antes de dar esta prueba por buena.


Prueba pendiente 2: un ciclo completo sobre una copia del canal

Primero, copia el .gestor/canal/ de un proyecto real a una carpeta de pruebas. Después, añade a codex.md una intervención nueva, «LATIDO: <fecha y hora>», y debajo una línea «Para Programator: <un encargo sencillo>». A continuación, ejecuta Programator sobre esa carpeta.

Comprueba en programator.md que la respuesta empieza con «LATIDO: AAAA-MM-DD HH:MM:SS», sin negrita, y lleva «LEÍDO:». Si el modelo reservó algo, la línea ya no está en estado.md. Por último, comprueba con una huella SHA-256 que codex.md y claude.md no han cambiado.


Prueba pendiente 3: coste por ciclo

Primero, deja Programator dos ciclos sin trabajo nuevo. Después, localiza en la consola (mezclado con la salida de Programator, ver «Dónde mirar la salida» en la prueba pendiente 1) lo que llama-server reporta por petición, y comprueba que los tokens de entrada por ciclo se mantienen por debajo de 3.000.


Prueba F — el motor arranca con un solo slot y el ciclo va a la velocidad que debe

Por qué existe. Es la prueba que habría ahorrado la mitad del rendimiento durante cinco versiones. Ninguna prueba automática puede hacerla: hace falta la tarjeta encendida y el modelo cargado.

Paso 0. Recompilar y copiar el ejecutable, o estarás probando la versión anterior:

    cargo build --release
    copy target\release\programator.exe portable\programator.exe

Paso 1. Comprobar lo que ofrece el encaje:

portable\programator.exe --diagnostico

Con el contexto por defecto (16384) y el margen de VRAM por defecto (512 MiB, «[motor] margen_vram_mib»), la línea «Encaje:» dice cuántas de las 40 capas se pedirán. La cifra depende de la memoria libre de la tarjeta en ese momento y, si el banco ya midió ese modelo en esta tarjeta con el mismo contexto y la misma caché, de esa medida, así que aquí no se da una fija: anótala. Las 39 de 40 que se esperaban antes en una RTX 4070 Ti SUPER libre eran con el margen antiguo de 1024 MiB y ya no sirven de referencia. Si ofrece claramente menos de lo que la tarjeta libre debería admitir, mira «[motor] contexto» en tu programator.toml.

Paso 2. Arrancar el ciclo y publicar un encargo cualquiera. Con la tarjeta en el mismo estado, la línea «Arrancando el motor — encaje: …» tiene que pedir las mismas capas que dijo --diagnostico en el paso 1. Después, mirar la primera línea que escribe el motor al cargar:

srv load_model: initializing, n_slots = 1, n_ctx_slot = 16384

Lo que hay que ver es n_slots = 1. Si dice 4, --parallel no está llegando al motor y el modelo está perdiendo capas en la CPU sin que nada lo avise.

Paso 3. En el mismo registro, buscar el tiempo de generación del encargo:

slot print_timing: ... eval time = ... ( ... ms per token, 18.35 tokens per second)

Lo esperable son 18 tokens por segundo o más. Si está cerca de 10, hay capas en la CPU que no deberían estar ahí. La medida de referencia del 22/09/2026 sobre el Devstral: 9,8 t/s con la configuración de la 0.5.0, 18,4 t/s con la de la 0.6.0, y 23,0 t/s con las 40 capas en la tarjeta.


Prueba G — el primer encargo de la sesión se atiende solo

Por qué existe. Es un defecto que ya se dio, y ninguna prueba automática puede cubrirlo: hace falta un motor de verdad tardando de verdad en cargar. Hasta la 0.7.1, el primer encargo de cada sesión se quedaba colgado para siempre si nadie volvía a escribir en el canal.

Paso 1. Asegurarse de que no hay ningún llama-server corriendo. Es la clave de la prueba: se trata de que Programator arranque el suyo y lo pille cargando.

Paso 2. Arrancar portable\programator.exe y esperar a ver el informe de arranque.

Paso 3. Publicar un solo encargo en el canal, en una intervención nueva con su línea «Para Programator: …».

Paso 4. No tocar nada más. Ni el canal, ni los ficheros, nada.

Lo que debe verse, en este orden:

    Novedades en el canal: atendiendo…
    Arrancando el motor — encaje: …
    El motor local todavía está cargando el modelo: se reintenta en el ciclo siguiente.
    Se retoma lo que quedó para esta vuelta: el modelo cargando o un buzón a medio escribir.
    Encargos atendidos: 1 (fallos al publicar: 0).

La línea que importa es la cuarta. Si tras «todavía está cargando» no aparece nada más y el programa se queda mudo, el defecto ha vuelto. Las líneas segunda a cuarta se repiten mientras el modelo carga.

Hechas F y G el 25/11/2026 en la máquina Linux de pruebas, con una GTX 1070 Ti de 8 GB, llama-server b10993 con CUDA 12.8 y el modelo de 9B: las 33 capas y la de salida en la tarjeta, 5,4 GiB ocupados, n_slots = 1 y entre 27 y 29 tokens por segundo. El primer encargo se atendió solo, a los 99 segundos de publicarlo, sin tocar nada.


Prueba H — Programator no presupone el proyecto (0.9.0)

Por qué existe. Ninguna prueba automática puede comprobar que el arnés no ensucia un repositorio ajeno ni que arranca sin una persona delante: hacen falta una carpeta de proyecto de verdad y dos arranques seguidos. Es lo que falló la jornada entera del 23/09/2026 en uso real.

Paso 0, y no se salta. Copiar el ejecutable recién compilado sobre el portable:

    cargo build --release
    copy target\release\programator.exe portable\programator.exe

Probar con un binario viejo da síntomas desconcertantes.

Paso 1: arranca sin diálogo. Con una carpeta de proyecto cualquiera que no sea la habitual:

portable\programator.exe --ruta "C:\ruta\a\otro\proyecto"

Debe entrar en el ciclo sin abrir ningún diálogo y escribir en la consola una línea «Carpeta de trabajo: … — pedida en la línea de órdenes».

Paso 2: no ensucia la raíz. Mirar la raíz de esa carpeta: no puede haber ningún fichero nuevo. Las instrucciones tienen que estar en .gestor\programator\PROGRAMATOR.md, junto a lectura.json.

Paso 3: las instrucciones dicen la verdad. Abrir ese PROGRAMATOR.md e ir a la sección «Cómo se comprueba lo que entregas». Tiene que nombrar exactamente los comprobadores que haya en [verificacion.comprobadores] del TOML en vigor, y ninguno más. Si no hay ninguno configurado, debe decir que no hay ninguno, no callarse. En ningún caso puede aparecer cargo si el proyecto no es de Rust.

Paso 4: se acuerda de la carpeta. Cerrar y volver a arrancar, esta vez sin --ruta, con «[carpeta] ruta» comentada en el TOML y con «[carpeta] preguntar_siempre = false». Debe ir a la misma carpeta del paso 1, sin abrir el diálogo, y decir «la última en la que se trabajó». El fichero portable\ultima-carpeta.txt debe contener esa ruta.

Después, poner «preguntar_siempre = true» (que es el valor de fábrica) y arrancar otra vez igual: ahora sí tiene que abrirse el diálogo, aunque el fichero de memoria siga ahí con la ruta buena.

Paso 5: la ventana declarada es la real. Abrir .gestor\canal\COMO-ENCARGAR-A-PROGRAMATOR.md y comprobar que la cifra de tokens que declara es la misma que «[motor] contexto» del TOML en vigor. Para asegurarse de que no es coincidencia, cambiar contexto en el TOML, rearrancar y ver que la guía cambia con él.

Paso 6: la línea del canal no engaña. Encargarle un fichero de una extensión que no tenga comprobador configurado. Cuando entregue, su buzón debe decir «SIN COMPROBAR — no hay comprobador configurado para «.xx»», nombrando la extensión. Si dice «sin verificar», la 0.9.0 ha retrocedido.

Paso 7: no rompe lo que ya estaba. En una carpeta que ya tenga su PROGRAMATOR.md en la raíz, arrancar y comprobar que ese fichero se sigue usando, no se modifica y no se crea un segundo en .gestor\programator\.


Prueba I — el banco de modelos mide lo que dice

Por qué existe. Las pruebas automáticas del banco pasan los encargos con un motor de mentira y lanzan las pruebas ocultas contra un lanzador de mentira. Solo esta prueba junta el banco con el motor real, con las pruebas ocultas de verdad y con una persona que puntúa a mano.

Antes de nada, dónde. Esta prueba ocupa la tarjeta durante horas y ejecuta código del modelo en el equipo donde corre Programator: Programator no usa ninguna otra máquina. Conviene hacerla en una máquina de pruebas, nunca en el equipo de uso diario, y dejarla limpia al acabar.

Paso 0: binario nuevo y configuración. Como en la prueba H, copiar el ejecutable recién compilado sobre el portable. Copiar evaluacion\banco\banco.ejemplo.toml a evaluacion\banco\banco.toml. Las pruebas ocultas van encendidas por defecto, también sin sección [comprobacion_local]; solo hace falta descomentarla para poner en [comprobacion_local.nombres] los nombres que pida ese sistema, y no puede llevar «activa = false». Comprobar con --diagnostico que el modelo cabe entero en la VRAM libre: si no cabe, la velocidad medida no sirve de referencia.

Paso 1: la tanda. Desde la raíz del repositorio:

portable\programator.exe --banco evaluacion\banco

Antes de empezar debe decir cuántos encargos y semillas va a pasar, cuánto calcula que tardará y que el código del modelo se ejecutará en este equipo, dentro de la carpeta comprobacion de la tanda. No pide ninguna autorización. Mientras dura, una línea por encargo.

Paso 1b: si fallan las pruebas ocultas, no se repite la tanda. Si la fase 2 falla, el banco tiene que decir dónde está pasadas.toml y con qué orden se termina. Lanzar esa orden (--banco-comprobar <tanda>): no carga el modelo, y las notas que deja son las mismas que habría dejado la tanda completa. Pasó dos veces el 12/11/2026, cuando las pruebas iban todavía a una máquina aparte; las dos se terminaron así, sin repetir los 42 minutos de tarjeta.

Paso 2: el equipo queda como estaba. Al terminar, comprobacion\ ya no existe dentro de la tanda, y el informe.md dice si quedó algo fuera de ella.

Paso 3: las notas de oficio son las de una persona. Escoger dos encargos de oficio y una semilla. Copiar a mano su carpeta trabajo\<id>-semilla-<s>-pruebas a una carpeta aparte (y borrarla después), compilar y pasar las pruebas como lo haría una persona, y comparar con comprobaciones_superadas y comprobaciones_total del resultados.toml. Tienen que coincidir.

Paso 4: las rúbricas. Abrir los ficheros de rubricas\, puntuarlos según la rúbrica de cada uno y rehacer el informe:

portable\programator.exe --banco-informe evaluacion\banco\resultados\<tanda>\resultados.toml

El aviso de rúbricas pendientes tiene que desaparecer del informe.md y aparecer la media de criterio.

Paso 5: repetible. Fijar capas_gpu en banco.toml y pasar una segunda tanda con la misma orden y la misma configuración. Después:

portable\programator.exe --banco-comparar evaluacion\banco\resultados\<tanda-1> evaluacion\banco\resultados\<tanda-2>

Tiene que decir «Las dos tandas son repetición una de otra», con todas las pasadas idénticas. Si dice que no son comparables, el motivo va primero (otras capas, otra versión…). Si alguna pasada se separa, nombra la vuelta: se abren las dos conversaciones de esa pasada en trabajo/<id>-semilla-<s>/.gestor/programator/ y se mira qué cambió antes de comparar modelos. La excepción declarada es una pasada cortada por el tiempo máximo, que depende del reloj y sale marcada.

Paso 6: el registro de modelos. Con todas las rúbricas de una tanda puntuadas:

portable\programator.exe --registro-anotar evaluacion\banco\resultados\<tanda>

Tiene que decir «Anotado en …registro-de-modelos.toml», con el modelo, la tarjeta y las notas de las tres familias, que tienen que coincidir con las del informe.md de la tanda. Repetir la orden tiene que decir que sustituye a la entrada anterior y que ninguna cifra cambia. Con una tanda anterior al 12/11/2026 tiene que negarse, porque no guarda la tarjeta.

Después se arranca Programator sobre una carpeta de prueba y se abre .gestor/canal/COMO-ENCARGAR-A-PROGRAMATOR.md. La sección «En qué acierta y en qué no, medido» tiene que traer la tabla del registro, con la fecha y la tarjeta de la tanda, y no nombrar el proyecto privado en que se midió al principio. Con otro contexto en programator.toml que el de la tanda, tiene que llevar el aviso «Ojo».


Prueba J — la comprobación local, sin máquina aparte

Por qué existe. Las pruebas automáticas de la comprobación local usan un lanzador de mentira y no ejecutan más que un echo. Solo esta prueba ejecuta el código del modelo con bash, las herramientas de verdad y las variables que desvían las cachés, y mira si queda algo fuera.

Nunca en el equipo de uso diario. Se ejecuta código del modelo sin revisar. Se hace en una máquina Windows de pruebas, que se deja limpia al acabar.

Paso 0: lo que hay. En la máquina de pruebas: el ejecutable, evaluacion\banco\encargos\, una tanda ya pasada con su resultados.toml, pasadas.toml y trabajo\, y un banco.toml copiado de banco.ejemplo.toml con [comprobacion_local.nombres] descomentada y los nombres que pida ese Windows. Anotar qué herramientas hay: bash de Git for Windows, Python, Node, .NET, Lua, SQLite y Rust.

Paso 1: apagadas no ejecuta nada. Las pruebas ocultas van encendidas por defecto: comentar o quitar [comprobacion_local] no las apaga. Se apagan con «activa = false» en [comprobacion_local] de banco.toml. Así, programator --banco-comprobar <tanda> termina sin crear comprobacion\ y sin ejecutar código del modelo. Cada encargo de código cuyas pruebas no pudieron dar nota y que trae rubrica.md deja su fichero en rubricas\, con el código entregado, para puntuarlo leyéndolo; solo los que no traen rubrica.md salen «no evaluado», con el motivo. Con una sección [comprobacion] de las de antes, se niega a arrancar y dice que se cambie por [comprobacion_local].

Paso 2: la comprobación. Quitado el «activa = false», y sin pedir autorización (ejecutar en el equipo donde corre es para lo que nació Programator):

programator --banco-comprobar <tanda>

Tiene que decir que comprueba en este equipo y en qué carpeta, y avisar de las herramientas que no responden. Al terminar se tienen que cumplir tres cosas. La primera, que comprobacion\ ya no existe dentro de la tanda. La segunda, que el informe.md dice «en el equipo que pasó la tanda (windows)» y que fuera no quedó rastro, o lista lo que quedó. La tercera, que las notas de oficio coinciden, herramienta a herramienta, con las de la misma tanda comprobada en una máquina Linux de pruebas. Si alguna no coincide, se explica antes de dar la prueba por buena.

Paso 3: el bash de WSL se rechaza. Si la máquina tiene WSL, poner en interprete el bash.exe de System32: tiene que negarse y explicar por qué.

Hecha el 12/11/2026 en una máquina Windows de pruebas. Las 51 notas coinciden con las de Linux, sin rastro fuera. El paso 3 no se pudo hacer porque la máquina no tenía WSL. Lo que conviene saber para repetirla es lo siguiente.

Un Windows recién instalado no trae Git, Node, .NET, Lua ni SQLite. Sin el bash de Git no empieza. Sin las demás, sus encargos se quedan sin nota de las pruebas ocultas y pasan a rubricas\, para puntuarlos leyendo el código (los encargos de código del banco traen todos su rubrica.md; uno sin ella saldría «no evaluado»). Se pueden instalar con winget, y al terminar se deja la máquina como estaba.

En ese Windows hacen falta python3 = "python" y "lua5.4" = "lua" en [comprobacion_local.nombres].

Si una nota no coincide con la de Linux, se mira primero si la entrega es la misma y si algo se compiló fuera de la copia de la entrega. Así se encontró la carpeta común de cargo, que dejaba a una entrega heredar lo compilado para otra.


El aislamiento (mejoras del 12/11/2026)

Las mismas reglas: en máquinas de pruebas, nunca en el equipo de uso diario, y cada una devuelta a su estado limpio al acabar.

Paso 4: la etiqueta y la tabla funcionan. En la máquina Windows de pruebas, desde la raíz del repositorio:

cargo test --test aislamiento_windows -- --ignored --test-threads 1

Un proceso de integridad baja no puede escribir en una carpeta normal y sí en una marcada. Y la tabla de conexiones ve la de un proceso del Job a un servidor de la prueba en 127.0.0.1. Desde la 1.7.0 las mismas pruebas comprueban el AppContainer, como cuenta el paso 8; van de una en una porque una de ellas quita y vuelve a dar la entrada al escritorio de la sesión.

Paso 5: aislado, las mismas notas. El paso 2 con el banco.toml de antes, que no escribe aislamiento, así que va con integridad_baja. Las 51 notas tienen que coincidir con las de Linux, sin rastro fuera, y el informe tiene que decir cómo se aisló. Si una herramienta falla por el aislamiento, se busca qué escribe y dónde, se desvía a la carpeta de la tanda con su variable, y se repite. Las dudas de partida: dotnet y el registro de usuario, npm y %APPDATA%\npm, y el estado del bash de Git.

Paso 6: escribir fuera falla, y el árbol muere entero. Con una ficha de prueba, que solo existe para esta aceptación, se comprueban dos cosas. Primero, una orden que crea un fichero en %USERPROFILE% y otro en C:\ tiene que fallar las dos veces. Después, una orden que deja un hijo colgado (sleep 600 & y luego sleep 600), con un tiempo_maximo_comprobacion_segundos corto: al vencer no queda ningún proceso de ese árbol en el Administrador de tareas.

Paso 7: un intento de red hace fallar el paso. Se preparan tres comprobaciones: una con curl https://example.com, otra que lo hace sin proxy (curl --noproxy '*' https://example.com) y otra con python -c "import urllib.request; urllib.request.urlopen('https://example.com')". Las tres cuentan como fallidas aunque salieran con 0. Las fichas van con el bash de Git, que corre fuera del AppContainer y tiene red, así que los tres intentos se ven por sus conexiones TCP; las consultas de nombres no se ven. La terminal lo dice al terminar la semilla, con el encargo y la semilla, una vez y sin repetir destinos, y el informe añade «cuenta como fallida». En la misma tanda, E04 y E06 tienen que descargar en [preparar] sin que nada salga anotado: sus notas, como en Linux.

Paso 8: el AppContainer (1.7.0). En la máquina Windows de pruebas, con Git for Windows instalado, el paso 4 tiene que dar todas sus pruebas en verde. Entre otras cosas, comprueban que el código aislado no lee un fichero de la carpeta personal ni la carpeta de otra orden, que no abre conexiones ni a 127.0.0.1 de fuera ni a la dirección de la red, que sí usa 127.0.0.1 para un servidor suyo, que cargo, rustc y python funcionan dentro, que corre con integridad baja, que recibe las variables que le da Programator y no las que Windows le cambia, y que al terminar se retira el permiso de su carpeta y se borra su perfil. Desde el 17/12/2026, dos más comprueban el bash de Git del banco, que va fuera del AppContainer: que funciona con tuberías, subcapas, hijos, temporales y utilidades de msys, y que corre con integridad baja, escribe en su carpeta y no en la personal y sí lee la carpeta personal, como dice el Manual. Después, el paso 2 con el bash de Git: las notas tienen que coincidir con las de Linux. Al acabar, en %LOCALAPPDATA%\Packages no tiene que quedar ninguna carpeta programator.codigo.*. Las carpetas de herramientas concedidas (.rustup, .cargo\bin y las dos de Visual Studio en ProgramData) llevan una entrada para el SID S-1-15-3-1024-1790614644-2743389171-595754893-1370706894-3869229078-2588083529-745275158-3347852279, que se retira con icacls carpeta /remove:g *S-1-15-3-1024-1790614644-2743389171-595754893-1370706894-3869229078-2588083529-745275158-3347852279; la máquina se devuelve después a su estado limpio.

Hecho el 17/12/2026 en una máquina Windows de pruebas sin Git, la parte de las pruebas automáticas. Con Git for Windows portátil en esa máquina, el mismo día se midió que el bash de Git no arranca en el AppContainer y se sacó de él; con ese cambio pasaron todas las pruebas del paso 4, y una tanda de 51 pasadas comprobada con --banco-comprobar dio sus pruebas ocultas sin ningún fallo de msys (las de Node, .NET, Lua y SQLite, sin nota, porque esa máquina no las tiene). El paso 2 entero, con las notas frente a las de Linux, queda sin hacer.

Paso 8: Linux, sin red. En una máquina Linux de pruebas, con [comprobacion_local]: las 51 notas, y una orden con curl que no llega a la red. Si la máquina prohíbe los espacios de nombres de usuario, el mensaje tiene que explicarlo y decir que existe aislamiento = "ninguno".


Prueba K — la revisión de modelos, autónoma, de la búsqueda al informe

Por qué existe. Las pruebas automáticas de la revisión usan un catálogo falso, un taller falso y una mesa falsa. Solo esta prueba habla con Hugging Face de verdad, baja un modelo entero, suelta el motor, pasa el banco, cambia (o no) el modelo por defecto y lo retira. Sigue plantillas/revision-mensual.md.

En el portable de uso real, y sin pedir permisos. Quien dirige abre los dos y lee el informe. Las pruebas ocultas de las tandas se ejecutan en ese mismo equipo, el único que usa Programator, sin autorización de ninguna clase.

Paso 0: lo que hay. Copiar el ejecutable nuevo al portable. En el programator.toml del portable, identidades_que_ordenan = ["Agente 1"] (y el buzón del agente empieza por # Bandeja de Agente 1); en banco/banco.toml, sin «activa = false» en [comprobacion_local], para que las pruebas ocultas sigan encendidas como vienen por defecto. Si el programator.toml aún trae maquina_autorizada u otra clave de la máquina en [revision], Programator arranca igual y avisa de cada una. Anotar el modelo en uso y qué hay en modelos/.

Paso 1: quien dirige abre los dos. Programator sobre la carpeta del portable y el modelo de pago sobre la misma carpeta. Le pide al de pago que mire si hay modelos mejores.

Paso 2: buscar. El de pago deja «revisión: buscar». Programator, sin cargar el motor, publica cuántos candidatos hay y dónde está candidatos.md. Un «revisión: buscar» desde otro buzón se rechaza con su motivo.

Paso 3: probar. El de pago elige y pide «revisión: probar». Programator tiene que hacer cinco cosas. Primero, soltar el motor propio antes del banco: en el administrador de tareas, un solo llama-server, el del banco. Segundo, negarse con un candidato que no está en la lista, y seguir con el siguiente. Tercero, si las pruebas ocultas de un candidato fallan, dejarlo «sin comprobar» con su motivo, sin esperar ni reintentar, para que el cerrar lo vuelva a intentar. Cuarto, publicar cómo quedó cada candidato y las rúbricas que puntuar. Quinto, con un encargo normal después, arrancar otra vez el motor con el modelo por defecto.

Paso 4: puntuar y cerrar. Un «revisión: cerrar» con rúbricas sin nota no hace nada y las lista. Puntuadas, el cierre anota el registro, aplica la regla y lo publica. Si el modelo por defecto no gana nada y hay otro que lo sustituya, programator.toml cambia «[motor] modelo» y conserva los comentarios, el ciclo lo dice en la terminal, y el siguiente encargo arranca el nuevo.

Paso 5: la retirada. Para verla sin tocar los modelos de verdad: un .gguf falso dentro de modelos/, con una entrada de registro que no gane nada. El cierre lo anota con su motivo y lo borra.

Paso 6: el informe. El de pago deja revisiones/AAAA-MM/informe.md y lo resume en su buzón. Quien dirige lo lee y no ha tenido que autorizar nada.


Prueba L — el modelo de cada clase, la memoria y soltar el modelo (1.0.0)

Por qué existe. Las pruebas automáticas de la 1.0.0 usan motores de mentira: ninguna carga dos modelos de verdad, ni mide la memoria de la tarjeta, ni suelta un llama-server real. Solo esta prueba ve la junta entera con la GPU.

Paso 0: lo que hay. Dos modelos en modelos/, los dos medidos por el banco en esta tarjeta y anotados en el registro, que ganen clases distintas: la tabla «Qué modelo atiende cada clase de encargo» de COMO-ENCARGAR-A-PROGRAMATOR.md tiene que mostrar dos modelos distintos en negrita. En programator.toml, soltar_modelo = 1, para no esperar los quince minutos de «auto», y intervalo_segundos con su valor por defecto, 30 (sin la línea, o quitando la que la cambie). Anotar la memoria libre de la tarjeta antes de arrancar.

Paso 1: arrancar. Programator sobre una carpeta de prueba. Programator no lanza llama-server al arrancar: el latido no dice modelo_cargado hasta el primer encargo, y lo dice en cuanto hay un motor propio cargado.

Paso 2: dos encargos, dos clases. En una misma intervención, dos encargos para Programator con líneas Clase: de clases que ganen modelos distintos, y un tercero sin línea Clase:. Se tiene que ver en la terminal y en el administrador de tareas que llama-server se carga como mucho una vez por modelo, que los encargos del modelo ya cargado van primero, y que nunca hay dos llama-server a la vez.

Paso 3: lo que dice cada entrega. Cada una lleva su línea Memoria: con el modelo que la atendió, sus capas y las tres cifras de memoria, separadas por puntos medios. El historial de encaje de la carpeta del agente tiene la misma línea con su hora. Comparar la memoria libre al terminar con la del administrador de tareas.

Paso 4: una clase que no existe. Un encargo con Clase: inventada se atiende con el modelo por defecto y su entrega lo avisa con la lista de clases que valen.

Paso 5: soltar. Sin encargos nuevos, al minuto o poco más la terminal dice que suelta el modelo, el administrador de tareas ya no muestra llama-server, la memoria de la tarjeta vuelve a la del paso 0 y el latido deja de decir modelo_cargado. Un encargo nuevo lo vuelve a cargar.

Paso 6: la cola de pendientes. Con espera_de_carga_segundos = 1, en una misma intervención, dos encargos de clases con modelos distintos, uno del modelo que ya está cargado. Ese se atiende primero; el otro pide cambiar de modelo, y como la carga tarda más de un segundo, no se pierde: queda como pendiente en el registro de encargos del agente, en .gestor/<agente>/encargos/, y se atiende en una vuelta posterior. El primer encargo de una pasada no sirve para esto: si su modelo aún carga, la pasada espera a la vuelta siguiente sin pasar por la cola. Volver a dejar espera_de_carga_segundos como estaba.

Al terminar, devolver soltar_modelo a su valor.


Prueba M — el trato con el agente que encarga y los avisos de la 1.0.0

Por qué existe. Las pruebas automáticas componen estas líneas y estos avisos con textos de prueba; ninguna los ve en un canal de verdad, con un agente escribiendo, el vigilante del proyecto y un Python del equipo. Los pasos que atienden un encargo necesitan el motor y un modelo reales. Los pasos 1, 8 y 11 no los necesitan, y el 6 necesita una GPU que Programator pueda medir, pero no carga ningún modelo.

Paso 0: lo que hay. El ejecutable recién compilado copiado sobre el portable, como en la prueba H, y una carpeta de proyecto de prueba vacía, distinta de la carpeta de instalación de Programator. En programator.toml, «[revision] identidades_que_ordenan = ["Agente 1"]».

Paso 1: el vigilante. Arrancar Programator con --ruta sobre la carpeta de prueba. La consola tiene que decir «Dejado el vigilante del canal en <carpeta>\.gestor\vigilante\gestor-vigilante.exe: avisa al agente cuando Programator responde», y el fichero tiene que estar ahí (gestor-vigilante, sin extensión, en Linux). Cerrar y volver a arrancar: esa línea ya no sale, y el fichero no se ha sustituido. Si el paquete no trae el vigilante y el proyecto no tiene uno, sale en su lugar un aviso de que el agente tendrá que mirar el canal por su cuenta.

Paso 2: da igual quién abre antes. Con Programator cerrado y una carpeta de prueba nueva, en la que Programator nunca ha respondido, escribir el buzón del agente, .gestor\canal\agente1.md, con «# Bandeja de Agente 1» como primera línea y debajo una intervención con su línea «Para Programator: …». Arrancar después Programator: tiene que atender ese encargo sin que nadie vuelva a tocar el canal. Repetir en el otro orden, con Programator ya en marcha antes de publicar el encargo: también se atiende.

Paso 3: la respuesta despierta a quien encargó. En el buzón de Programator, .gestor\canal\programator.md, la respuesta al encargo del paso 2 lleva, tras su línea LATIDO, la línea «Para Agente 1: respuesta a <nombre del encargo>», donde el nombre es lo que iba tras los dos puntos de «Para Programator:». Con el vigilante lanzado por el agente con la identidad Agente 1 («.gestor/vigilante/gestor-vigilante --hasta-cambio --agente "Agente 1"»), la respuesta lo despierta.

Paso 4: el acuse con la etiqueta propia. Publicar un encargo cuya línea encargue también a otro agente, por ejemplo «Para Agente 2: X1-A. Para Programator: PG-A cuenta las líneas». La respuesta tiene que llevar «Para Agente 1: respuesta a cuenta las líneas» y, debajo, «RECIBIDO <hora>: PG-A», con la hora de la respuesta: la etiqueta es la del propio «Para Programator:», no la X1-A del primer destinatario, y no se repite en la línea Para. Un encargo sin etiqueta se responde sin línea RECIBIDO.

Paso 5: sin cabecera no se despierta a nadie. Publicar un encargo desde un buzón cuya primera línea no sea «# Bandeja de <identidad>», por ejemplo claude-1.md sin cabecera. La respuesta se publica igual, sin línea Para, y lleva al final de su texto un aviso de que la primera línea de «claude-1.md» no es «# Bandeja de <tu identidad>» y de que esa respuesta no avisará a nadie. La consola dice además que el buzón «claude-1.md» no empieza por «# Bandeja de <identidad>». Tampoco despierta a nadie un buzón llamado claude.md sin cabecera: el nombre del fichero no cuenta.

Paso 6: sin modelos o sin ninguno que quepa. Con una GPU medida, apuntar «[revision] carpeta_de_modelos» a una carpeta vacía y arrancar. La lista de modelos disponibles dice que no hay ninguno, y la consola avisa de que no hay ningún modelo en esa carpeta, explica qué hacer sin descargar nada por su cuenta y dice que se ha avisado en el canal. En programator.md tiene que aparecer una intervención con «Para Agente 1: no hay ningún modelo en la carpeta de modelos». Después, devolver la carpeta de modelos y poner un «[motor] vram_maxima_mib» tan bajo que ningún modelo pueda tener tres cuartos de sus capas en la tarjeta: el aviso dice entonces que ningún modelo cabe, y la línea del canal es «Para Agente 1: ningún modelo cabe en esta tarjeta». Con «identidades_que_ordenan» vacía, la consola dice que no se avisa en el canal porque falta esa clave. Al terminar, quitar vram_maxima_mib.

Paso 7: la revisión se pide en la carpeta de instalación. Desde el buzón de Agente 1 en la carpeta de prueba, que no es la de instalación, publicar «Para Programator: revisión: buscar». La respuesta tiene que decir que la revisión no se atiende y que se hace en la carpeta donde está instalado Programator, nombrándola, con que hay que cerrar Programator y abrirlo allí junto con el agente que la vaya a llevar. No busca nada. El mismo aviso del paso 6, en la carpeta de prueba, también nombra la carpeta de instalación como el sitio adonde ir.

Paso 8: la versión instalada más nueva que la publicada. Con red y «[actualizaciones] comprobar» en su valor por defecto, mientras la última versión publicada en GitHub sea anterior a la instalada, el arranque tiene que decir «No hay en GitHub ninguna versión de Programator más nueva que la <instalada>», y no que ya es la más reciente. Sin red, tiene que decir que no se pudo comprobar, con la causa, y seguir arrancando igual.

Paso 9: el latido vuelve a reposo al publicar. Mientras Programator atiende un encargo, .gestor\programator\latido.json dice «atendiendo». En cuanto la respuesta aparece en programator.md, tiene que decir «reposo», sin esperar al final de la vuelta. Si el encargo se aborta, se queda en «error».

Paso 10: las propuestas de Python. Con un Python instalado y sin comprobador de .py en «[verificacion.comprobadores]», el arranque dice que las propuestas .py se comprueban con ese Python, compilando su sintaxis sin ejecutarlas. Encargar una propuesta .py: la respuesta tiene que decir que pasa la comprobación o que no la pasa, y no SIN COMPROBAR, y el fichero, en .gestor\candidatos\programator\, tiene que acabar en salto de línea. Después, poner en «[verificacion] python» una ruta que no exista y rearrancar: la consola avisa de que no se encontró Python, nombrando lo que probó, y de que las propuestas .py quedarán SIN COMPROBAR; y una propuesta .py nueva sale en la respuesta con «SIN COMPROBAR — no hay comprobador configurado para «.py»». Al terminar, quitar esa línea.

Paso 11: las claves retiradas solo avisan. Añadir a programator.toml «buzon = "x.md"» en [agente], «umbral_lineas = 100» en una sección [poda] y «buzones_que_ordenan = ["claude.md"]» en [revision], y arrancar. Programator tiene que arrancar igual y avisar de cada una: que programator.toml la trae y ya no vale, la consecuencia y qué hacer. La de buzones_que_ordenan dice además que hay que cambiarla por identidades_que_ordenan. Al terminar, quitar las tres.


Prueba N — reponer un modelo útil que falta (1.1.0)

Por qué existe. Las pruebas automáticas de la reposición usan un Hugging Face y una descarga de mentira: ninguna baja un modelo de verdad, ni comprueba su huella contra el fichero real, ni arranca Programator con un modelo menos. Se hace con la tarjeta, en una copia del portable, para no tocar el que usas a diario.

Paso 0: lo que hay. En la copia, un registro con al menos un modelo que gane alguna clase en esta tarjeta y no sea el de programator.toml, y su fichero en modelos/. Anotar su nombre, su huella del registro y el tamaño del fichero. En programator.toml, «[revision] identidades_que_ordenan = ["Agente 1"]».

Paso 1: el aviso. Sacar ese fichero de modelos/ (moverlo fuera de la copia, no borrarlo) y arrancar Programator en la carpeta de instalación de la copia. La consola tiene que decir, en un bloque aparte, que falta en «modelos» un modelo que es el mejor en algo, nombrarlo con la clase que gana y explicar que lo repone «revisión: buscar». Ni un byte descargado: el arranque no sale a Hugging Face.

Paso 2: el origen. Si el modelo se midió antes de la 1.1.0, su entrada del registro no tiene origen. Pedir «revisión: buscar» desde el buzón de Agente 1. Si su repositorio está en la tabla de modelos, el registro gana su tabla origen, con el repositorio y el fichero de Hugging Face. Si no está y ninguna lista de candidatos guardada lo tiene, la respuesta lo pone «sin reponer» porque no se sabe de dónde salió: en ese caso, añadir a [revision] procedencias la organización de su repositorio, dejar busquedas vacía para que no filtre y repetir.

Paso 3: la reposición. La respuesta de «revisión: buscar» empieza por el bloque «Reposición:» con «repuesto» y ese fichero, y candidatos.md, en revisiones/AAAA-MM/, tiene el apartado «Modelos del registro que faltaban». El fichero vuelve a modelos/ con el nombre del registro, no con el de Hugging Face, y con el mismo tamaño. Comprobar su SHA-256 contra la huella anotada (en Windows, «certutil -hashfile <fichero> SHA256»). En los candidatos, ese fichero sale como «ya en el registro» y no se ofrece para probar.

Paso 4: sin aviso. Volver a arrancar Programator: el aviso del paso 1 ya no sale.

Al terminar, borrar la copia del portable.


Prueba O — el motor con clave y sin CORS abierto (1.2.0)

Por qué existe. Las pruebas automáticas comprueban la línea de arranque, la variable de entorno y las cabeceras contra un servidor de mentira. Que llama-server de verdad exige la clave, que deja de avisar de CORS y que Programator sigue atendiendo con ella solo se ve con el motor encendido.

Paso 1: el arranque. Con «[motor] clave = "auto"», arrancar Programator y dejar que cargue el modelo. En el registro de llama-server ya no sale el aviso de que CORS permite todos los orígenes sin clave. Junto a programator.toml aparece el fichero .clave-del-motor, con una línea de 64 caracteres hexadecimales.

Paso 2: sin clave, nada. Desde otra consola, «curl -s -o NUL -w "%{http_code}" http://127.0.0.1:8080/props» (en Linux, -o /dev/null) da 401, y lo mismo una petición a /v1/chat/completions. «curl http://127.0.0.1:8080/health» sigue dando 200, porque esa ruta es pública.

Paso 3: con clave, sí. Repetir la petición a /props con «-H "Authorization: Bearer <la clave del fichero>"»: da 200 y el JSON de llama-server.

Paso 4: el trabajo de siempre. Un encargo cualquiera se atiende como antes.

Paso 5: el cierre de golpe, que es distinto en cada sistema. En Windows, matar Programator desde el Administrador de tareas, sin tocar llama-server: llama-server muere con él, porque va en un Job que se cierra al terminar Programator, y al volver a arrancarlo se lanza un motor nuevo. En Linux, matar Programator con kill -9, sin tocar llama-server: llama-server muere con él en menos de un segundo, porque se lanza ligado a Programator, y al volver a arrancarlo se lanza un motor nuevo. Antes, comprobar con ps que el proceso del motor se llama llama-server y lleva su línea de siempre. En los dos sistemas, matar Programator en cuanto publique una respuesta y volver a arrancarlo: ese encargo no se atiende otra vez. Después, cambiar a mano la clave del fichero, escribir un encargo nuevo y arrancar otra vez: al atenderlo, la consola dice que en el puerto hay un llama-server que no acepta la clave de Programator, y no arranca otro encima. En Windows, para tener ese motor en marcha sin Programator, se lanza llama-server a mano en el puerto antes de arrancar. El aviso sale al atender, no al arrancar, porque solo entonces hace falta el motor. Cerrar a mano el motor que quede al terminar.

Hecha el 25/11/2026 en la máquina Windows de pruebas, con la GTX 1070 Ti, llama-server b10993 y el modelo de 9B, cuando en Windows el motor todavía quedaba en marcha al matar Programator. Los cinco pasos salen como se describían entonces; el paso 5 en Windows, tal como se describe ahora, no se ha repetido con la tarjeta. La primera vez, el paso 5 encontró un fallo: el estado de un encargo respondido no llegaba al disco hasta el final de la vuelta, y al matar Programator justo después de responder, el mismo encargo recibió tres respuestas. Quedó arreglado antes de repetirla. También salió que la línea de la GPU escribía los GiB con coma y la del encaje con punto, y ahora las dos usan coma.


Prueba P — preparar una propuesta sin tocar el proyecto (1.2.0)

Por qué existe. Las pruebas automáticas preparan con órdenes de mentira. Que cargo formatea, compila y prueba de verdad en la copia, aislado y sin red, solo se ve en un equipo con Rust instalado. Se hace en las máquinas virtuales de pruebas, nunca en el equipo de uso diario.

Paso 1: el proyecto. En un proyecto Rust de prueba con alguna dependencia en su Cargo.toml, descomentar en programator.toml la tabla preparacion.ordenes.rs del ejemplo. En Ubuntu 24.04 y posteriores, poner también el envoltorio con bwrap que trae el ejemplo, con su marca {tapar_con_bwrap}. Encargar a Programator una función y esperar al aviso de la propuesta.

Paso 2: preparar. Escribir en el buzón del agente «Para Programator: preparar: <nombre del aviso> en src/lib.rs». En la pasada siguiente, sin cargar el modelo, Programator contesta con cada orden (cargo fetch, cargo fmt, cargo build --offline y cargo test --offline), con lo que cambiaría en src/lib.rs y con la ruta de la copia, dentro de .gestor/programator/preparacion. El src/lib.rs del proyecto sigue igual y no aparece ningún target nuevo fuera de la copia.

Paso 3: sin envoltorio, con aviso. En Ubuntu 24.04 o posterior, quitar el envoltorio de programator.toml y repetir: con bwrap instalado, las órdenes van con el de bwrap, que es el respaldo de fábrica, y sin ningún aviso. Con envoltorio_de_respaldo = [] en [preparacion], o sin bwrap, desde la 1.7.0 las órdenes se lanzan igual, sin red propia ni carpetas tapadas, y la terminal avisa una vez de cada capa que falta, con cómo reforzarla; un build.rs que intente systemd-run --user por el bus de sesión falla con «Operation not permitted», porque el filtro de sockets no le deja crear un socket UNIX, y no aparece nada en la carpeta personal. Con exigir_aislamiento_completo = true en [preparacion], la respuesta dice que no se pudo aislar con unshare y que es por esa clave, no lanza ninguna orden (tampoco cargo fetch) y sí cuenta la copia y el cambio. Y si el proyecto es miembro de un workspace de más arriba, cargo fetch pasa en la copia, que lleva una sección [workspace] vacía en su Cargo.toml, y el Cargo.toml del proyecto no cambia.

Paso 3 bis, solo en Windows: con capas de menos. Con un usuario de Windows sin elevar y lectura_del_codigo con una carpeta de C:\ProgramData que sea de los administradores, preparar avisa una vez de que el código del modelo no puede leer esa carpeta, nombrándola con la causa, y las órdenes siguen en su AppContainer; con exigir_aislamiento_completo = true, no se lanzan. Lanzar Programator dentro de un Job que no deje crear otro (por ejemplo, desde una herramienta que lo haga) avisa de que las órdenes van sin Job; con la clave, no se lanzan. Y una orden de [preparacion] que lance el bash de Git avisa de que va sin AppContainer; con la clave, no se lanza.

Paso 4: la caducidad. Escribir «Para Programator: rechazada: <nombre del aviso>»: en la pasada siguiente, las copias de esa propuesta desaparecen de .gestor/programator/preparacion.

Paso 5, solo en Linux: sin tus ficheros. Añadir al proyecto de prueba un build.rs que intente escribir un fichero en la carpeta personal y leer ~/.bashrc, y repetir el paso 2: cargo build falla con «Permission denied» en las dos cosas, el fichero no aparece en la carpeta personal, y las demás órdenes funcionan como antes. Lo mismo tiene que pasar con el envoltorio de bwrap (comprobado a mano el 17/12/2026 en la máquina Linux de pruebas, Ubuntu 26.04 con Linux 7.0 y Landlock 8, con una orden suelta: escribe en su carpeta y no fuera ni lee ~/.bashrc). En un núcleo sin Landlock, las órdenes se lanzan y la terminal avisa de que el código puede leer y escribir tus ficheros; con exigir_aislamiento_completo = true, la respuesta dice que no se pudo aislar porque el núcleo no trae Landlock y no lanza ninguna orden aislada.

Paso 6, solo en Linux: sin los sockets del equipo. Con una sesión de escritorio o por SSH, que tiene su bus en /run/user, cambiar el build.rs del paso 5 por uno que mire si existen /run/user/<tu uid>/bus y /tmp/.X11-unix y que intente conectarse al primero, y repetir el paso 2: cargo build cuenta que no ve ninguno de los dos y que no se conecta, aunque fuera de Programator existan. Dejar además, fuera de Programator, un socket escuchando en /var/tmp y otro en /dev/shm (por ejemplo con python3 -c "import socket,time; s=socket.socket(socket.AF_UNIX); s.bind('/var/tmp/prueba.sock'); s.listen(); time.sleep(600)", y lo mismo con /dev/shm), y que el build.rs los busque también: tampoco los ve ni se conecta. Copiar el proyecto de prueba a una carpeta dentro de /tmp y repetirlo desde allí: las órdenes siguen encontrando la copia y la carpeta de cachés. Con el envoltorio de bwrap sin la marca {tapar_con_bwrap}, las órdenes se lanzan sin las carpetas tapadas y la terminal lo avisa; con exigir_aislamiento_completo = true, la respuesta dice que no se pudieron tapar las carpetas y no lanza ninguna orden aislada.

Hecha el 25/11/2026 en la máquina Linux de pruebas, Ubuntu 26.04, con el envoltorio de bwrap. Los cuatro pasos salen como se describen: pasan cargo fetch, cargo fmt y, sin red, cargo build y cargo test; el src/lib.rs del proyecto no cambia y no aparece ningún target fuera de la copia. Sin el envoltorio, la respuesta dice que unshare no pudo aislar y no lanza nada. La primera vez no se pudo preparar: el aviso nombraba la propuesta «lib.rs» y el registro la guardaba como «src/lib.rs». Quedó arreglado antes de repetirla.


Prueba Q — el reparto de la memoria con la tarjeta de verdad (1.2.0)

Por qué existe. Las pruebas automáticas calculan el reparto con modelos inventados y comprueban la línea de arranque sin lanzar nada. Que llama-server b10993 acepta las opciones nuevas, que deja de verdad en el procesador lo que se le pide y que lo que ocupa se parece a lo calculado solo se ve con el motor y la tarjeta. Se hace en una máquina con GPU de NVIDIA y el paquete de Programator, nunca en una prueba automática.

Paso 1: las opciones existen. Lanzar el llama-server empaquetado con --help y comprobar que salen --n-cpu-ffn, --n-cpu-moe, --override-tensor, --no-kv-offload, --cache-type-k, --cache-type-v y --load-mode, y que no salen --no-mmap ni --mlock.

Paso 2: nada cambia por defecto. Con programator.toml sin ninguna de las claves nuevas, arrancar Programator y anotar la línea de arranque de llama-server que se ve en el Administrador de tareas (o con ps en Linux): es la misma que con la 1.1.0, sin --n-cpu-ffn, --no-kv-offload ni --load-mode.

Paso 3: ffn_en_cpu = "auto". Poner vram_maxima_mib por debajo de lo que pide Devstral entero (por ejemplo 12288) y ffn_en_cpu = "auto". Al arrancar, el aviso dice cuántas capas dejan la FFN en la memoria del equipo, la línea de llama-server lleva --n-cpu-ffn con ese número y la memoria que ocupa en la tarjeta queda por debajo del tope. Un encargo cualquiera se atiende, más despacio.

Paso 4: la caché en el equipo. Con cache_en_cpu = true, la línea lleva --no-kv-offload y la tarjeta ocupa menos que en el paso 2.

Paso 5: el margen del banco. Pasar una tanda corta del banco de modelos sin claves nuevas: el informe trae la línea «Margen de VRAM en esta máquina» con lo que ocupó, lo calculado y el margen_vram_mib recomendado, y programator.toml no ha cambiado.

Hecha el 25/11/2026 en la máquina Linux de pruebas, con una GTX 1070 Ti de 8 GB. En una tarjeta así, Devstral sin claves nuevas no se usa: solo le caben 21 de sus 40 capas, por debajo de los tres cuartos. La línea por defecto del paso 2 se comprobó con el modelo de 9B, en la prueba F. Paso 3, con vram_maxima_mib = 6144: --n-cpu-ffn 34, 5289 MiB en la tarjeta y el encargo atendido a 1,9 tokens por segundo. Paso 4, con el modelo de 9B: --no-kv-offload, 5213 MiB frente a 5519 y de 27 a 13 tokens por segundo. Paso 5, con una tanda de un encargo: «Margen de VRAM en esta máquina: -1105 MiB (ocupó 5500 MiB y el cálculo daba 6605)». La primera vez, el banco se detuvo en el primer encargo porque esperaba a que su propio buzón se quedara quieto, y el aviso del paso 3 decía que el modelo cabía entero. Las dos cosas quedaron arregladas antes de repetirla.


Prueba R — cancelar un encargo a media respuesta (1.4.0)

Por qué existe. Las pruebas automáticas cortan la respuesta de un motor de mentira y comprueban que la conexión se cierra. Que llama-server b10993 deja de generar en cuanto se cierra la conexión lo dice su código, pero solo se ve con el motor y la tarjeta de verdad. Se hace en una máquina con GPU y el paquete de Programator, nunca en una prueba automática.

Paso 1: un encargo largo. Pedirle a Programator algo que tarde, por ejemplo «escribe un módulo de Rust con veinte funciones documentadas, cada una con sus pruebas». Esperar a que la tarjeta esté trabajando: en el Administrador de tareas (o con nvidia-smi) el uso de la GPU sube.

Paso 2: cancelar. Escribir en el mismo buzón «Para Programator: cancelar: <etiqueta del encargo, como PG-12>». En unos dos segundos (los 500 ms de mirar_cancelacion_cada_ms más lo que tarda llama-server en ver la conexión cerrada; el paso 4 da por buena una espera de hasta 2,5 segundos), el uso de la GPU cae, y la respuesta de Programator dice que el encargo se canceló a petición de quien lo encargó, también si se cancela mientras el modelo escribe su primera respuesta.

Paso 3: el siguiente, en el acto. Publicar otro encargo corto. Se atiende enseguida, sin esperar a que termine la respuesta cancelada, y su respuesta no trae nada del encargo cancelado.

Paso 4: cancelar mientras procesa el contexto. Repetir el paso 2 con un encargo que haga leer un fichero grande, y cancelar antes de que el modelo empiece a escribir. También se corta, aunque algo más tarde que mientras escribe. El 28/11, con Devstral y 31 de 40 capas en la tarjeta, cayó a 1,77 s de publicar la cancelación, frente a 1,05 s escribiendo. Se da por bueno por debajo de dos segundos y medio.

Hecha el 28/11/2026 sobre la 1.4.0, en Windows, con una tarjeta de 16 GB. La primera vez, cancelar durante la primera llamada al modelo daba el encargo por no empezado. Quedó arreglado antes de publicarla, y en la repetición la respuesta cancelada llevó su línea Memoria y la respuesta se cortó en 1,53, 1,59 y 1,72 segundos.


Prueba S — la memoria que el usuario da a Programator (1.4.0)

Por qué existe. Las pruebas automáticas calculan con modelos de juguete lo que va a la RAM y deciden si cabe en el tope. Que la RAM medida es la del equipo, que llama-server carga de verdad con esa parte en el procesador y que el rechazo llega antes de lanzarlo solo se ve con el motor real. Se hace en Windows y en Linux, en una máquina con GPU y el paquete de Programator, nunca en una prueba automática.

Paso 1: la fila de la RAM. Arrancar con programator.exe --diagnostico, sin las claves nuevas. Sale la fila RAM con lo disponible y el total, que coinciden con lo que dicen el Administrador de tareas (o free -m en Linux), y «sin tope para el modelo». La fila Encaje es la de la 1.2.0, más lo que va a la RAM si algo va.

Paso 2: un modelo que no cabe en la tarjeta, con RAM. Configurar un modelo que no quepa entero en la tarjeta (en una de 8 GB, Devstral) y poner ram_maxima_mib con lo que dice la fila Encaje más un giga. Programator lo elige, llama-server arranca y un encargo cualquiera se atiende, más despacio.

Paso 3: el mismo, con 0. Con ram_maxima_mib = 0, el arranque del motor dice cuánta RAM necesita el modelo y que el tope es 0, y llama-server no llega a lanzarse (no aparece en la lista de procesos).

Paso 4: los recortes. Con ram_maxima_mib mayor que la RAM del equipo, al arrancar sale el aviso con las tres cifras y la fila RAM da como tope la total menos reserva_ram_mib. Con vram_maxima_mib mayor que la tarjeta, sale el aviso y se usa la tarjeta entera.

Paso 5: la revisión. Con un tope de tarjeta menor que ella, programator.exe --revision-buscar ya no propone modelos que solo cabían en la tarjeta entera.

Hecha el 28/11/2026 sobre la 1.4.0, en Windows, con una tarjeta de 16 GB. Los cinco pasos salieron bien en lo que piden. Dos textos estaban mal: con ram_maxima_mib = 0, el aviso prometía unas capas que no se iban a cargar, y con un vram_maxima_mib mayor que la tarjeta se nombraba ese tope. La lista de candidatos traía también cabezas de borrador, que no son modelos. Quedó arreglado antes de publicarla, y la repetición salió bien.


Prueba T — la tabla de modelos para este equipo (1.4.0)

Por qué existe. Las pruebas automáticas leen respuestas de Hugging Face guardadas y recortadas, y un Hugging Face de mentira. Que la consulta de verdad da lo mismo, que las cifras de la tabla cuadran con la web y que un modelo de la tabla se baja, pasa el banco y vuelve a la tabla medido solo se ve con red, el motor y la tarjeta de verdad. Se hace en Windows, en una máquina con GPU y el paquete de Programator, nunca en una prueba automática.

Paso 1: la tabla con red. Con programator.exe --modelos, la terminal dice cuántos ficheros y repositorios tiene, cuántos caben enteros y con parte en la RAM, y la ruta de revisiones/modelos/modelos.md. Se eligen al azar tres filas de modelos.md y se comparan con su página de Hugging Face: los likes y las descargas (que pueden haber cambiado unos pocos desde que se pidió), la licencia, el tamaño del fichero y el contexto. Si modelos.md dice que cabe entero un fichero de hasta X GiB, ningún fichero marcado «entero en la tarjeta» pasa de X.

Paso 2: la tabla por el canal. Desde el buzón de Agente 1, «Para Programator: modelos:» como primera línea. Contesta con el mismo resumen y la ruta, sin esperar a que cargue el modelo si estaba cargando, y sin que Agente 1 esté en identidades_que_ordenan, con Programator abierto en un proyecto que no es su carpeta de instalación.

Paso 3: probar uno de la tabla. Con Programator abierto en su carpeta de instalación y Agente 1 en identidades_que_ordenan, «Para Programator: modelos: probar <repositorio> <fichero>» con un fichero pequeño que quepa entero. Programator lo descarga comprobando su huella, le pasa el banco y anota el registro como en revisión: probar. Tras puntuar y cerrar la revisión, un --modelos nuevo muestra esa fila con lo que midió el banco y, si gana algo, marcada «(elegido)». Sin Agente 1 en la lista, el mismo pedido se rechaza diciendo quién puede hacerlo. Antes de cerrar, el resultados.toml de la tanda da 0 en U05 a un modelo que no contesta nada útil: un fichero limpio solo vale 5 si la respuesta dice SIN HALLAZGOS. El cierre no retira ningún modelo que gane algo. Hecha el 29/11/2026 sobre la 1.4.0, con granite-4.0-350m: U05 dio 0 en las tres semillas y el cierre solo retiró a granite. La primera vez, U05 le dio un 5 por no decir nada, y el cierre retiró a Qwen2.5-Coder-7B; quedó arreglado antes de repetirla.

Paso 4: la tabla guardada. Un segundo programator.exe --modelos el mismo día, con la red cortada, da la tabla guardada con su fecha, sin preguntar nada a Hugging Face.

Paso 5: el recordatorio. Con recordar_la_tabla = "semana" y la hora de recordatorio-de-la-tabla.toml (en .gestor/programator del proyecto) puesta a mano ocho días atrás, al arrancar sale el recordatorio en la terminal y en el buzón de Programator, con una línea Para a cada identidad de identidades_que_ordenan. Al reiniciar no se repite.

Hecha el 28 y el 29/11/2026 sobre la 1.4.0, en Windows; el resultado del paso 3 está en su párrafo.


Prueba U — un buzón ajeno enorme y un encargo corto (1.5.0)

Por qué existe. Las pruebas automáticas recortan las novedades con un motor de mentira que cuenta los tokens que se le dicen. Que la cuenta que hace Programator antes de enviar coincide con lo que el motor recibe de verdad, que la conversación cabe con un buzón ajeno de cientos de kilobytes y que el modelo encuentra lo que se le dejó fuera solo se ve con llama-server y el modelo reales. Se hace en una máquina con GPU y el paquete de Programator, nunca en una prueba automática.

Paso 1: preparar el canal. En un proyecto de prueba, con los valores de fábrica de contexto, paralelo, tope_novedades_porcentaje y reserva_para_la_respuesta, arrancar Programator y esperar al aviso de que escucha. Después, escribir en .gestor/canal/ el buzón de otro agente, por ejemplo probador.md, con unos 200 KB de intervenciones que empiecen cada una por su línea LATIDO, y en la primera de todas una palabra clave que no se repita, como CENTINELAPRIMERO. Ninguna de esas intervenciones lleva una línea Para Programator. Este buzón y el encargo del paso 2 se escriben a la vez, dentro de la misma comprobación del canal (cada 30 segundos de fábrica): las novedades son lo que se escribió desde la última comprobación, y un buzón que llegó antes, sin ningún encargo, ya se dio por leído y no viaja con el encargo.

Paso 2: el encargo corto. Desde un buzón distinto, y en la misma comprobación que el paso 1, publicar una intervención con «Para Programator: dime en una frase la palabra clave en mayúsculas que hay al principio de probador.md; no escribas ninguna propuesta». El encargo se atiende y la respuesta da CENTINELAPRIMERO: el modelo tuvo que leerla con leer_fichero, con la ruta que le dio la línea que dice cuántos bytes se omitieron de ese buzón, porque esa parte no le llegó con las novedades.

Paso 3: el registro. En .gestor/programator/sesion.log hay una línea «novedades recortadas» con un buzón y los bytes omitidos, y una línea «ocupación» con los tokens contados por el motor, por debajo de la ventana. Esa cifra coincide con los tokens que dice haber leído el motor para esa petición: en la línea print_timing de llama-server, total_tokens menos eval_tokens. En todo el fichero no aparece CENTINELAPRIMERO ni ninguna otra palabra del buzón o del encargo: solo cifras, nombres de funciones y la huella de dieciséis cifras del encargo.

Paso 4: el encargo, entero. Repetir el paso 2 con un encargo que lleve debajo unas cuarenta líneas de texto con otra palabra clave en la última. La respuesta la menciona: lo que se recorta son las novedades de los otros buzones, nunca el encargo.


Prueba V — un encargo que no cabe en la ventana (1.5.0)

Por qué existe. Las pruebas automáticas deciden que un encargo no cabe con una cuenta inventada. Que con el motor real un encargo demasiado largo se cierra sin consultarle, con un solo aviso, y deja en el registro lo necesario para entender por qué, solo se ve con llama-server y el modelo reales. Se hace en una máquina con GPU y el paquete de Programator, nunca en una prueba automática.

Paso 1: un encargo que no cabe. Con contexto = 8192 y paralelo = 1 en la sección del motor, arrancar Programator y publicar un encargo con «Para Programator: resume este texto» y debajo unos 60 KB de texto pegado. El motor cuenta los tokens, pero no se le pide la respuesta: en la consola no aparece ninguna línea print_timing de llama-server para ese encargo.

Paso 2: un solo aviso. La respuesta en el buzón de Programator dice que no ha enviado el encargo al modelo, cuántos tokens ocupaba, cuántos caben dejando la reserva para la respuesta y qué hacer: acortarlo, pedir que lo largo se lea con leer_fichero o subir contexto. Es el único aviso: ni en la respuesta ni en la terminal sale además el de que la conversación va justa de ventana.

Paso 3: la ficha, cerrada. La ficha del encargo, en .gestor/programator/encargos/ con el nombre de su huella, queda en estado cerrado, no atendido ni pendiente. Al reiniciar Programator, el encargo no se vuelve a intentar.

Paso 4: el registro. En .gestor/programator/sesion.log hay una línea «encargo sin enviar, no cabe» con la huella, los tokens y lo que cabe, y debajo un bloque «FALLO en arnés: EncargoQueNoCabe» con la causa probable, que trae las cifras del momento, y qué mirar primero, que remite a esta prueba. No aparece ninguna palabra del texto pegado.


Prueba W — la comprobación diaria del motor en GitHub (1.6.0)

Por qué existe. El flujo .github/workflows/motor-diario.yml solo corre en GitHub: baja llama.cpp, compila Programator en sus ejecutores y escribe avisos y peticiones de cambio en el repositorio. Las pruebas automáticas cubren la lógica que decide de su guion (herramientas/motor-diario/prueba_motor_diario.py), los textos que escribe (herramientas/motor-diario/prueba_textos_motor_diario.py) y la extracción de las listas, pero no la ejecución entera, que necesita la red, los ejecutores y el GITHUB_TOKEN. Se hace en el repositorio publicado, después de publicar la versión, desde la pestaña Actions y sobre la rama principal.

Antes de empezar. En los ajustes del repositorio, Actions, General, tiene que estar marcada la opción que deja a GitHub Actions crear peticiones de cambio («Allow GitHub Actions to create and approve pull requests»); sin ella, el trabajo que informa falla al abrir la petición.

Paso 1: una compilación buena. Lanzar «Motor diario» con «Run workflow», dejando vacía la compilación. El primer trabajo dice qué estable ha encontrado y qué compilación nombra su nightly-tag.txt. Si esa compilación no está en motor/compatibles.toml, los dos trabajos de comprobación bajan el paquete de CPU y el modelo, dicen que sus huellas casan, compilan y escriben dos tablas de la comprobación con todos los puntos bien: una con el modelo en un fichero y otra con el mismo modelo partido en dos por el llama-gguf-split del paquete. El último trabajo abre una petición de cambio «llama.cpp bNNNNN comprobado» desde la rama motor-diario/bNNNNN, que solo añade una entrada al final de motor/compatibles.toml con sus arquitecturas, sus pre-tokenizadores y los cuatro paquetes de CUDA con su huella y su tamaño. Las huellas coinciden con las de la publicación de esa compilación en GitHub.

Paso 2: no se duplica. Lanzarlo otra vez con la compilación escrita a mano en «compilacion». La comprobación se repite, pero no se abre una segunda petición: la misma se pone al día (otro empujón a su rama y el mismo texto con la ejecución nueva). Solo se pone al día la que abrió el flujo: si una persona tiene abierta una con el mismo título, no la toca y abre la suya. Lanzarlo una tercera vez sin compilación, con la petición aún abierta, también la pone al día; aceptada la petición, la siguiente ejecución termina en el primer trabajo diciendo que la compilación ya está en la lista. Y lo mismo si se lanza a mano con una compilación que ya está en la lista, como la b13368: termina en el primer trabajo diciendo que ya está en motor/compatibles.toml, sin comprobarla, sin crear una entrada repetida y sin abrir petición ni aviso.

Paso 3: una compilación que falla. Lanzarlo con una compilación antigua que no admita alguna de las opciones con que Programator arranca el motor (por ejemplo, una anterior a la opción --n-cpu-moe). Los trabajos de comprobación salen en rojo con la tabla y la causa con nombre, y el último abre un solo aviso «llama.cpp bNNNNN rompe Programator» con las dos tablas y el enlace a la ejecución; a quien vigila el repositorio le llega por correo. Lanzarlo de nuevo con la misma compilación pone al día ese aviso en vez de abrir otro. Si el modelo pasa en un fichero y falla solo partido, el aviso es ese mismo y lo dice antes de las tablas («Falla solo el modelo partido»), con los sistemas en que pasa. Si lo que falla es ajeno al motor (una descarga cortada, la API de GitHub, Hugging Face, el disco, la compilación de Programator, un ejecutor que se cae o partir el modelo), no hay petición ni aviso de rotura: se abre un aviso «llama.cpp bNNNNN sin comprobar», la próxima ejecución vuelve a probar esa compilación, y el aviso se cierra solo cuando la comprobación llega a un resultado, el de esa compilación o el de una más nueva; entonces el comentario dice cuál la sustituye. Lo mismo pasa con el aviso «pasa, pero no llegó la lista nueva». El flujo solo tiene en cuenta, cambia y cierra los avisos que abrió él: si una persona tiene uno con el mismo título, no lo toca y abre el suyo. Si una descarga llega entera pero su huella no es la publicada, el aviso es «llama.cpp bNNNNN: una descarga no es la publicada»; ese no se cierra solo, y mientras siga abierto la compilación solo se vuelve a probar a mano. Si la huella sí casa pero el paquete no se puede descomprimir, lo publicado está roto: cuenta como fallo de esa compilación, con el aviso «rompe Programator», que nombra el paquete y dice la causa; quedarse sin disco o sin permisos al descomprimir es ajeno. Si una dirección no existe (404), porque aún no esté publicada o porque llama.cpp o Hugging Face la hayan movido, el aviso es el de «sin comprobar», pero nombra la dirección y dice que no es un corte de red: si sigue faltando al día siguiente, hay que corregirla al principio del guion. Eso vale para los trabajos de comprobación. Si el 404 sale en el primero, «consultar», que es el que busca la estable y su compilación, no se abre ningún aviso: el flujo termina en rojo en ese trabajo, los demás no se lanzan y la causa está en su registro.

Paso 4: la verificación de la petición. GitHub no lanza el flujo de verificación con una petición abierta por el GITHUB_TOKEN de otro flujo: lanzarlo a mano sobre la rama motor-diario/bNNNNN y comprobar que pasa antes de aceptar la petición. Al terminar, cerrar sin aceptar la petición y el aviso de prueba que no correspondan y borrar su rama.

Paso 5: pasa, pero no llegó la lista nueva. En una rama de prueba del repositorio, quitar compatibles.toml de lo que guarda el paso «Guardar el resultado» del trabajo de comprobación, y lanzar el flujo a mano desde esa rama con una compilación que no esté en la lista y que pase. Los dos trabajos de comprobación salen en verde, pero el último no abre la petición ni el aviso «rompe Programator»: abre un aviso «llama.cpp bNNNNN pasa, pero no llegó la lista nueva», que dice que no es un fallo de esa compilación y que la próxima ejecución la vuelve a probar. Al terminar, cerrar ese aviso y borrar la rama de prueba.


Prueba X — la puesta al día del motor con la tarjeta de verdad (1.6.0, al día con la 1.8.0)

Por qué existe. Las pruebas automáticas deciden la puesta al día con listas inventadas, descargan de una fuente de mentira y comprueban el motor nuevo con un motor de mentira. Que una compilación real se descarga con sus huellas, que pasa la comprobación con la tarjeta y el modelo del equipo y que el ciclo sigue atendiendo con ella solo se ve con red, llama-server y la GPU. Se hace en una máquina con GPU y el paquete de Programator, nunca en una prueba automática.

Antes de empezar. La lista se lee de motor/compatibles.toml en la rama principal del repositorio de la clave repositorio de [actualizaciones]. Programator solo se pone al día con compilaciones comprobadas con su misma versión MAYOR.MENOR, en la clave programator o en tambien_comprobada_con. La b13368, la de fábrica, se comprobó con la 1.6.0 y, en la lista de esta versión, también con la 1.7.0 y la 1.8.0; la de la rama principal no nombrará la 1.8.0 hasta que se publique, y mientras tanto una 1.8.0 con la b12977 no ve nada que poner (dice que no hay ninguna compilación comprobada con esta versión para su motor). Para esta prueba, antes de publicar, se apunta repositorio a un repositorio de prueba cuya rama principal tenga el motor/compatibles.toml de esta versión, y se vuelve a dejar como estaba al terminar.

Paso 1: un motor anterior instalado como lo instalan los guiones. En la carpeta herramientas, los paquetes de la b12977 de la lista para el sistema, descomprimidos, y la ficha herramientas/motor.toml con compilacion = "b12977" y su variante. La clave motor de [actualizaciones] sin tocar, que vale "automatico".

Paso 2: la descarga. Al arrancar, sin esperar a la descarga, la terminal dice que se usa el motor b12977 y que hay una compilación comprobada más nueva, la b13368, que se descarga ahora y se usará al próximo arranque. Al poco dice que la b13368 está descargada. En herramientas/motor-b13368 están sus ficheros y su ficha; el motor de herramientas sigue siendo el de antes, y un encargo de esa sesión se atiende con él (la línea de arranque de llama-server dice su compilación).

Paso 3: la adopción. Cerrar con Ctrl+C y arrancar otra vez. Antes de lanzar el motor, la terminal dice que comprueba la b13368 con la tarjeta y el modelo del equipo, y después que el motor pasa de la b12977 a la b13368 y cómo volver. En herramientas queda la b13368 con su ficha, en herramientas/motor-anterior la b12977, y herramientas/motor-b13368 ya no existe. En .gestor/programator/sesion.log hay una línea «motor puesto al día» con las dos compilaciones y el resultado, sin rutas. Un encargo corto se atiende con la b13368 en la GPU, a una velocidad parecida a la de antes.

Paso 4: avisar y nunca. Con motor = "avisar" y otra vez la b12977 en herramientas, el arranque solo dice que hay una compilación comprobada más nueva y no descarga nada; con "nunca", no dice nada de la lista. Con motor = "otra", Programator no arranca y el error dice qué valores valen, con un solo punto al final.


Prueba Y — volver al motor anterior (1.6.0, al día con la 1.7.0)

Por qué existe. Las pruebas automáticas mueven ficheros de juguete. Que la vuelta atrás deja un motor completo que arranca en la GPU, y que la compilación que se deja no vuelve sola, solo se ve con los paquetes de verdad. Se hace después de la prueba X, en la misma carpeta.

Paso 1: la vuelta. Con Programator cerrado, programator --motor-anterior dice que el motor vuelve de la b13368 a la b12977 y que la b13368 no se volverá a descargar ni a usar sola. En herramientas está la b12977 con su ficha, en herramientas/motor-anterior la b13368, y herramientas/motor-rechazadas.toml nombra la b13368.

Paso 2: no vuelve sola. Al arrancar, con motor = "automatico" y el repositorio de la prueba X, la terminal dice que la compilación comprobada más nueva no pasó en este equipo y no se vuelve a probar, y no descarga nada. Un encargo corto se atiende con la b12977.

Paso 3: otra vez adelante. Con Programator cerrado, un segundo programator --motor-anterior vuelve a la b13368, y herramientas/motor-rechazadas.toml ya no la nombra. Al arrancar, el motor es la b13368 y atiende un encargo corto.


Prueba Z — Qwen4-35B-A3B con la compilación de fábrica (1.6.0, al día con la 1.7.0)

Por qué existe. La 1.6.0 nace de un modelo que la compilación anterior no cargaba. Las pruebas automáticas comprueban con listas y cabeceras que la compilación de fábrica, hoy la b13368, reconoce su arquitectura y su pre-tokenizador, y calculan su encaje con una cabecera copiada, pero que lo carga de verdad, que atiende un encargo por el ciclo y que lo que ocupa en la tarjeta cuadra con lo calculado solo se ve con la GPU. Se hace en una máquina con GPU, el paquete de Programator con la b13368 instalada y el fichero Qwen4-35B-A3B Q4_K_M de ggml-org.

Paso 1: sin aviso. Con [motor] modelo apuntando a Qwen4-35B-A3B, el arranque no dice que el modelo sea más nuevo que el motor, y --modelos da en su fila, en la columna Motor, que el motor instalado lo reconoce. Con la b10993 en herramientas, en cambio, el arranque dice que el modelo es más nuevo que el motor, nombra su pre-tokenizador y la b13368, la compilación más nueva de la lista que lo reconoce, y no lanza llama-server.

Paso 2: el ciclo. Un encargo corto se atiende con respuesta del modelo. La línea de encaje del arranque dice cuántas capas van a la tarjeta y, desde la 1.8.0, de cuántas se quedan los expertos en la RAM; lo que ocupa el motor en la tarjeta con el modelo cargado, medido con nvidia-smi, cuadra con lo calculado dentro de un 10 por ciento o de 768 MiB, lo que sea mayor.

Paso 3: el banco, repetido. Se le pasa el banco a Qwen4-35B-A3B como en la prueba I. El informe de la tanda da el margen de VRAM medido sin decir que la carga llenó la tarjeta, o, si la llenó, lo dice, no recomienda margen y el registro de modelos no guarda esa medida. Se anotan sus notas por clase de encargo junto a las del modelo de referencia, para decidir si se queda.


Prueba AA — el encaje de la 1.7.0 con la tarjeta de verdad (1.7.0)

Por qué existe. La 1.7.0 calcula la memoria como llama.cpp b13368 en los modelos con ventana deslizante, en los recurrentes e híbridos, en los de atención latente y en los que no tienen caché; deja a llama-server que ajuste las capas de las arquitecturas cuya memoria Programator no sabe calcular; y arranca el motor con --fit off cuando las capas las decide Programator. Las pruebas automáticas comparan el cálculo con las fórmulas de la fuente de llama.cpp y miran la línea de arranque, pero ninguna enciende la tarjeta: que la previsión cuadra con lo que el motor ocupa de verdad, y que llama-server ajusta las capas cuando se le deja, solo se ve con la GPU. Se hace en una máquina con GPU y el paquete de Programator con la b13368 instalada.

Cómo se mide. En cada paso con un modelo cargado, la previsión es la cifra que la línea Encaje del arranque dice que piden las capas, y la medida es lo que ocupa llama-server en la tarjeta con el modelo cargado, con nvidia-smi. La medida solo vale si la tarjeta no está saturada, es decir, si con el modelo cargado quedan al menos 512 MiB libres; si quedan menos, se baja [motor] contexto o se fija capas_gpu en un número menor y se repite. Previsión y medida tienen que cuadrar dentro de un 10 por ciento o de 768 MiB, lo que sea mayor, y se anotan las dos cifras.

Paso 1: un modelo con ventana deslizante. Con [motor] modelo apuntando a un Gemma 3 que quepa entero en la tarjeta (por ejemplo, Gemma 3 4B en Q4_K_M) y capas_gpu en "auto", se arranca y se atiende un encargo corto. La previsión y la medida cuadran. Después se sube [motor] contexto al doble y se repite: la previsión crece bastante menos de lo que crecería la caché entera, porque las capas de la ventana solo reservan la ventana y no el contexto, y la medida sigue a la previsión.

Paso 2: un modelo recurrente. Lo mismo con Qwen4-35B-A3B, que no cabe entero en una tarjeta de 16 GiB. Con [motor] expertos_en_cpu = 0 deja parte de sus capas en la memoria del equipo, como en la 1.7.0; el reparto automático de la 1.8.0 se prueba en la AC. La línea Encaje dice cuántas capas van a la tarjeta, y previsión y medida cuadran. Es la misma carga que la del paso 2 de la prueba Z, así que se pueden hacer juntas.

Paso 3: la memoria nula. Con un modelo de embeddings de la familia BERT, se lanza programator --diagnostico --modelo seguido de su fichero, una vez con el contexto de la configuración y otra con [motor] contexto al doble. La cifra que piden las capas es la misma las dos veces, porque esos modelos no tienen caché; con un modelo de texto que quepa entero en la tarjeta, la misma prueba da una cifra mayor con el contexto doble.

Paso 4: capas ajustadas por llama-server. Con un modelo de una arquitectura cuya memoria Programator no calcula (por ejemplo, Kimi Linear, MiniMax M3 o DeepSeek 3.2, el que quepa en el equipo, aunque sea con parte en la memoria del equipo), capas_gpu en "auto" y sin nada en la CPU (tensores_en_cpu vacío, ffn_en_cpu a 0 y expertos_en_cpu en "auto" o a 0). La línea Encaje dice que llama.cpp reserva la memoria de esa arquitectura de una forma que Programator no sabe calcular todavía, cuántas capas caben contando solo los pesos y que las capas las ajusta llama-server al cargar el modelo, dejando libres tantos MiB de la tarjeta. En el registro del motor, en la ventana de Programator, se ve que llama-server mide la memoria y decide las capas que sube. Un encargo corto se atiende, y la línea de memoria de la entrega dice «las capas que ajustó llama-server en la tarjeta» en vez de una cifra. Con el modelo cargado quedan libres en la tarjeta, según nvidia-smi, al menos los MiB que decía el aviso, con la tolerancia de arriba. Si se pone vram_maxima_mib por debajo de la memoria libre, los MiB que se dejan libres suben en la diferencia.

Paso 5: con algo en la CPU, se pide un número. Con el mismo modelo y expertos_en_cpu = 1 (o un patrón en tensores_en_cpu), el arranque avisa de que llama-server no puede ajustar las capas por su cuenta y pide escribir en capas_gpu cuántas capas subir a la tarjeta, y el ciclo no atiende encargos con ese modelo. programator --comprobar-motor con el motor instalado y ese modelo no empieza y dice el mismo motivo, y herramientas/motor-rechazadas.toml no cambia: no se le apunta al motor como fallo. Con capas_gpu en un número, el modelo vuelve a cargar con esas capas.

Paso 6: Devstral, con --fit off y sin cambio de carga. Con la configuración de fábrica y Devstral, el registro del motor ya no trae el aviso con que llama-server cancelaba en cada arranque su propio ajuste porque las capas venían fijadas. La línea Encaje da las mismas capas que la 1.6.0 en el mismo equipo y con la misma memoria libre, el registro del motor dice que sube esas mismas capas, y un encargo corto va a una velocidad parecida a la de la 1.6.0.


Prueba AB — un modelo partido, de la descarga a la retirada (1.8.0)

Por qué existe. Las pruebas automáticas descargan partes de juguete de una fuente de mentira. Que Hugging Face entrega las de verdad, que se reanudan tras un corte, que llama-server las carga desde la primera y que lo que ocupan cuadra con lo calculado solo se ve con red y con la tarjeta. Se hace en una máquina con GPU y sitio en el disco para el modelo.

Antes de empezar. Lanzar programator --modelos y elegir en modelos.md un modelo que diga «partido en N ficheros» y quepa en el equipo, a ser posible de los más pequeños. Anotar el repositorio, el fichero de la primera parte, el tamaño y el espacio libre del disco.

Paso 1: la descarga y el corte. Lanzar programator --descargar-modelo con ese repositorio y ese fichero, y cerrarlo con Ctrl+C a mitad de la segunda parte. En modelos/ quedan la primera entera y la segunda acabada en .parcial, y programator --diagnostico no ofrece el modelo. Repetir la orden: no baja otra vez la primera, sigue la segunda donde estaba y termina con todas. Repetirla una vez más: dice que ya estaba y no baja nada.

Paso 2: el uso. Poner en [motor] modelo el nombre del modelo sin el número de la parte. El diagnóstico lo da una sola vez, con el peso de todas sus partes. Un encargo corto se atiende, y lo que ocupa el motor en la tarjeta, medido con nvidia-smi, cuadra con lo calculado dentro de un 10 por ciento o de 768 MiB, lo que sea mayor.

Paso 3: la retirada. Con ese modelo todavía en [motor] modelo, programator --retirar-modelo con el fichero de una de sus partes se niega y no borra nada. Con otro modelo en la configuración, la misma orden borra todas las partes, dice cuántas eran y el espacio libre del disco vuelve a ser el del principio.

Qué anotar. El modelo, cuántas partes tiene y cuánto pesa; en qué punto se cortó y desde dónde siguió; las capas y la memoria previstas y medidas; los tokens por segundo del encargo, y el espacio libre antes y después.


Prueba AC — Qwen4-35B-A3B con los expertos en 0 y en auto (1.8.0)

Por qué existe. Desde la 1.8.0, un modelo de expertos que no cabe entero deja en la RAM solo los expertos de unas capas, sin configurar nada. Que eso va al menos tan rápido como dejar capas enteras solo se ve con la tarjeta, y de ello depende que siga siendo el valor de fábrica. Se hace en una máquina donde el modelo no quepa entero, con el fichero Qwen4-35B-A3B Q4_K_M de ggml-org, el mismo contexto y sin otros programas en la tarjeta.

Paso 1: con 0. Poner [motor] expertos_en_cpu = 0 y capas_gpu = "auto", y arrancar. La línea Encaje dice cuántas capas van a la tarjeta y no habla de expertos. Si el modelo no llega a los tres cuartos de sus capas, el arranque dice que no se usa: se anota, y para medir la velocidad se escriben en capas_gpu las capas que dice que caben. Encargar tres veces el mismo trabajo corto y anotar la velocidad de cada uno.

Paso 2: con auto. Poner expertos_en_cpu = "auto", dejar capas_gpu = "auto" y arrancar. La línea Encaje dice de cuántas capas van los expertos a la RAM, y la línea de arranque de llama-server lleva --n-cpu-moe con ese número. Repetir los mismos tres encargos.

Paso 3: lo que dicen los demás. El arranque, programator --diagnostico y la lista de modelos disponibles dan el mismo reparto. En modelos.md, la fila de ese modelo dice cuánto va a la RAM sin poner «sin tope».

Resultado. Con "auto" la velocidad de escritura es al menos la de 0, y lo que ocupa en la tarjeta cuadra con lo previsto con la tolerancia de la prueba AB. Si va más lento, el valor de fábrica tiene que volver a 0.

Qué anotar. La tarjeta, su memoria libre y la RAM del equipo; y, de cada configuración, las capas en la tarjeta, las capas con los expertos en la RAM, la memoria prevista y la medida, y los tokens por segundo de los tres encargos, de lectura y de escritura.


Prueba AD — un motor con CUDA que no ve la tarjeta (1.8.0)

Por qué existe. Si llama-server no puede cargar su biblioteca de CUDA, sigue con el procesador sin decirlo. Programator se lo pregunta con --list-devices, y las pruebas automáticas usan motores de mentira que contestan lo que dice el código de llama.cpp. Que el motor de verdad contesta así, y cuánto tarda en hacerlo con la tarjeta, solo se ve con una tarjeta de NVIDIA. Los pasos son para Windows; en Linux son los mismos sin .exe y con libggml-cuda.so en lugar de ggml-cuda.dll.

Preparación, sin tocar la carpeta en que se usa Programator. En una carpeta nueva se copian programator.exe y programator.ejemplo.toml, este con el nombre programator.toml. Dentro se crean motor-sano y motor-danado, y en cada una se copian todos los ficheros del motor que se use (llama-server.exe y todas sus DLL, también las de cudart). En PowerShell, desde la carpeta nueva, se vacía la biblioteca de la copia: Clear-Content motor-danado\ggml-cuda.dll. El fichero tiene que quedar con 0 bytes, y el de motor-sano, con su tamaño. En programator.toml se escribe la ruta entera de un modelo que quepa en la tarjeta en la clave modelo de [motor], y en [actualizaciones], comprobar = false y motor = "nunca".

Paso 1: lo que contesta el motor. Lanzar .\motor-sano\llama-server.exe --list-devices y lo mismo con motor-danado. El sano escribe «Available devices:» y debajo la tarjeta, como CUDA0. El dañado escribe «Available devices:» y debajo «(none)». Los dos terminan con el código 0, que se ve en $LASTEXITCODE.

Paso 2: cuánto tarda. Medir (Measure-Command { .\motor-sano\llama-server.exe --list-devices }).TotalMilliseconds, una vez recién encendido el equipo y cinco seguidas después. Es lo que se añade a cada arranque. En una máquina virtual sin tarjeta fueron 0,1 segundos, y más de 20 la primera vez que se leían los ficheros. Las cinco seguidas tienen que quedar por debajo de los ocho segundos que espera el arranque; si no, el aviso no saldría nunca en ese equipo y hay que revisar ESPERA_AL_ARRANCAR, en src/motor/tarjeta_del_motor.rs. La primera puede pasarse: ese arranque sigue sin aviso. La puesta al día y --comprobar-motor esperan más, 90 segundos (ESPERA_AL_COMPROBAR).

Paso 3: el diagnóstico. Con binario = "motor-sano/llama-server.exe" en [motor], programator.exe --diagnostico dice en la línea «Motor:» «llama-server con CUDA» y su ruta, sin más. Con binario = "motor-danado/llama-server.exe" dice además que el motor no ve ninguna tarjeta y trabajará solo con el procesador, nombra la tarjeta del equipo y da tres causas posibles.

Paso 4: la comprobación. programator.exe --comprobar-motor motor-sano\llama-server.exe y la ruta del modelo: la tabla sale bien y debajo no hay ningún aviso. Con motor-danado, si el modelo llega a cargar dentro del tiempo de arranque, la tabla sale igual, debajo está el aviso de que el motor no ve ninguna tarjeta y $LASTEXITCODE sigue siendo 0; si no llega, la tabla da ese fallo y el aviso sale también.

Paso 5: la puesta al día. Seguir la prueba X hasta el final de su paso 2, en su carpeta de prueba. Antes de volver a arrancar, vaciar herramientas\motor-b13368\ggml-cuda.dll. Al arrancar, la terminal dice que no se pudo comprobar la b13368 porque no ve la tarjeta y que sigue el motor de ahora; en herramientas sigue la b12977, herramientas/motor-b13368 no se ha borrado y no hay ningún herramientas/motor-rechazadas.toml. Al borrar herramientas/motor-b13368 y arrancar dos veces, se descarga otra vez y se adopta.

Paso 6: repetir los pasos 1 a 3 con otra compilación, la b10993, si se tiene. Sin tarjeta, las dos contestan igual.

Qué anotar. La tarjeta y su controlador, las compilaciones probadas, lo que contesta cada una a --list-devices, los tiempos del paso 2 y la línea «Motor:» de cada caso. Al terminar, borrar la carpeta de la prueba.


Aviso: cómo muere llama-server al cerrar Programator

ServidorLocal (src/motor/proceso.rs) mata a llama-server en su Drop, pero Drop solo se ejecuta si el proceso termina de forma ordenada (la función main devuelve, o hay un panic! con unwind). Por eso Programator instala al arrancar un manejador de Ctrl+C y de las señales de terminar (en src/arbol_de_procesos/interrupcion.rs; src/motor/proceso/cierre.rs le entrega lo que hay que hacer): al recibirlo, mata el llama-server que arrancó, espera a que termine, anota en sesion.log qué llegó y sale con el código de la señal. En Linux, con el crate signal-hook, atiende SIGINT, SIGTERM y SIGHUP y sabe cuál fue: sale con 130, 143 o 129 y el registro dice «por Ctrl+C», «por una señal de terminar (SIGTERM)» o «por el cierre de la terminal (SIGHUP)». En Windows, con el crate ctrlc, atiende el aviso de la consola sin saber cuál fue, sale con 130 y el registro dice «por un aviso de la consola (Ctrl+C, Ctrl+Break o su cierre)».

En Windows, además, llama-server va desde la 1.7.0 en un Job que se cierra al terminar Programator (src/arbol_de_procesos.rs y src/aislamiento_windows.rs), así que muere con él por cualquier camino: Ctrl+C, cerrar la ventana de la consola, matarlo desde el Administrador de tareas o cerrar la sesión de Windows. En Linux, llama-server va en su propio grupo de procesos: Programator lo cierra con Ctrl+C, al cerrarse la terminal y con kill, y si se mata Programator con kill -9, llama-server muere igual, porque se lanza ligado a Programator (src/arbol_de_procesos/ligado.rs) y el núcleo lo mata cuando Programator desaparece. La prueba pendiente 1 de arriba debe repetirse cerrando con Ctrl+C y, en Windows, también cerrando la ventana de la consola, antes de darla por buena.
