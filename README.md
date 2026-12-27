Programator

Programator es una aplicación portable escrita en Rust para Windows y Linux que convierte un modelo de inteligencia artificial local, ejecutándose en la tarjeta gráfica del propio equipo, en un colaborador activo dentro del equipo de trabajo.

El agente se integra en el flujo del proyecto recibiendo encargos de desarrollo y entregando propuestas de código mediante el intercambio de archivos de texto en un canal compartido, sin enviar datos a servicios externos y con total independencia de conexiones remotas para la inferencia.

Esta versión está optimizada para trabajar dentro de Gestor Agentes, una aplicación libre que prepara el proyecto y abre Programator con un clic. Más abajo se explica qué es y dónde se consigue.


Principio rector de diseño

Todo el código y la arquitectura de Programator responden a una premisa de seguridad estricta: el modelo de lenguaje nunca escribe directamente en el proyecto.

El modelo no tiene permisos de edición sobre los archivos de trabajo ni acceso directo al sistema operativo. Para cualquier operación, solicita una acción formal a través de las herramientas proporcionadas por el arnés, y es este quien evalúa y concede o deniega cada petición de forma controlada. Las propuestas de código se escriben de manera aislada en un directorio de candidatos para que otro agente o un revisor humano las inspeccione, valide y traslade al código fuente definitivo.


Para qué sirve

Programator tiene sentido cuando trabajas con un modelo de pago y quieres que la parte más mecánica del trabajo la haga otro. Esa es la idea de la que nace, y de ahí salen cuatro usos que se han dado de verdad, no imaginados.

El primero es quitarle trabajo al modelo de pago. Hay tareas que un modelo local hace con garantías: auditar un fichero cargado de números sueltos y métodos largos, escribir una función acotada cuando le das los requisitos en una lista, traducir código siguiendo un patrón que ya existe. Encargarle eso libera cuota del modelo caro para lo que de verdad la necesita. Pero el ahorro de cuota no es lo que más se nota: lo que más se nota es que trabaja en paralelo. Mientras el modelo local dedica sus dos o tres minutos a una auditoría, quien lo dirige sigue con lo suyo. Al final de una jornada eso son varias tareas hechas que no han costado ni una espera.

El segundo es medir al propio modelo local. Un modelo no es bueno o malo en abstracto: es bueno en unas tareas y malo en otras, y la única forma de saber en cuáles es probarlo con encargos reales y verificar lo que entrega. Programator sirve para eso, y no es una suposición: el 22/09/2026 se hizo a mano una evaluación con diez encargos, semilla fija para que los resultados no dependan del azar y una configuración anotada, y el README de la carpeta evaluacion de este repositorio cuenta cómo se montó y qué salió. Los guiones, la configuración y los informes de aquella evaluación no se publican; lo que sí está es su resumen, y de ahí salieron las cifras que hoy usamos para decidir qué encargarle. Desde la versión 0.12.0 esa medida la hace el propio Programator con su banco de modelos, que está en evaluacion/banco: quince encargos fijos que se pasan a cualquier modelo con varias semillas y se puntúan siempre de la misma manera. Ese mismo banco sirve para lo otro que hay que medir, que es la configuración: temperatura, tamaño de contexto, cuántas capas caben en la tarjeta. Cambiar un parámetro y ver qué pasa deja de ser intuición y pasa a ser una medida.

El tercero es que tu código no sale de tu máquina. La inferencia ocurre entera en tu propia tarjeta gráfica: el modelo local lee tus ficheros, escribe sus propuestas y no manda una sola línea a ningún servicio. Para trabajo bajo acuerdo de confidencialidad, o simplemente si prefieres que tu código no viaje, eso puede ser la diferencia entre poder usar una herramienta así o no poder.

Conviene aclarar qué significa exactamente, porque es fácil entenderlo de más. Que la inferencia sea local no quiere decir que puedas trabajar sin conexión. Programator no tiene una consola donde tú escribas: recibe los encargos leyendo ficheros de texto del canal, y quien normalmente los escribe es otro agente, que sí es un modelo de pago y sí necesita internet. Así que en el uso habitual hace falta conexión, igual que antes.

Lo que se queda en casa es tu código y lo que el modelo local hace con él, que no es poco. Y si alguna vez quisieras prescindir del agente que dirige, nada impide que escribas tú mismo el encargo a mano en el buzón del canal con un editor de texto, porque el arnés solo busca una línea que diga Para Programator dentro de un fichero del canal. El manual de uso cuenta cómo hacerlo, en la forma de trabajo «Escribiéndole tú, sin ningún agente», con su inconveniente: nadie revisa lo que entrega el modelo local antes de que llegue a tu código.

El cuarto es probar otros modelos. Programator no está casado con el modelo con el que se ha desarrollado. Si quieres saber qué te daría otro modelo local, puedes cambiarlo en la configuración y pasarle el mismo banco de pruebas, con los mismos encargos y la misma semilla, y comparar resultados que significan algo porque las condiciones fueron idénticas. Visto así, esto es también un banco de pruebas para decidir con qué modelo quedarse.


Para qué no sirve

Contar solo lo que hace bien sería venderlo por encima de lo que da, así que aquí va la otra mitad. Todo lo que sigue está medido en una prueba de uso real, con catorce encargos sobre un proyecto de verdad, todos verificados contra el código.

No le pidas que diagnostique la causa de un fallo. Es lo que peor hace con diferencia: en la prueba real acertó cero de doce, y las doce explicaciones sonaban plausibles. Si necesitas saber por qué algo se comporta como se comporta, mide tú; un modelo local no sustituye una medición.

No le preguntes por bibliotecas, versiones ni parámetros de una interfaz de programación. Se las inventa, y lo hace justo donde más daño causa: no en las preguntas raras, sino en las razonables, donde lo inventado suena a algo que debería existir. Además no puede comprobarlo, porque no navega ni consulta documentación.

No le des un fichero que crees limpio para que te lo confirme. Ante un fichero cuidado no dice «no veo nada»: rellena con hallazgos inventados. Su acierto sube cuando el fichero de verdad tiene defectos, y se desploma cuando no los tiene.

No esperes que apruebe, firme ni acepte nada. No es una limitación temporal, es el principio de diseño: el modelo no dispone de ese verbo y no va a disponer de él.

Y verifica siempre lo que entregue. No por desconfianza, sino porque verificarlo es barato y equivocarse no lo es.


Un modelo para cada clase de encargo

Desde la versión 1.0.0, Programator no está atado a un solo modelo. El banco mide cada modelo por clases de encargo (auditar, escribir una función acotada, validar, diagnosticar y otras) y guarda las notas en un registro. El agente que dirige escribe en el encargo una línea Clase: con el nombre de la clase, y Programator carga el modelo que mejor la hace en tu tarjeta antes de atenderlo. Sin esa línea lo atiende el modelo de la configuración, como siempre.

La memoria de la tarjeta se decide con tres opciones de la configuración. Con capas_gpu en auto usa las capas que el banco midió para ese modelo en tu tarjeta; vram_maxima_mib pone un tope de memoria; y soltar_modelo decide cuándo se descarga el modelo para dejar la tarjeta libre, por defecto tras quince minutos sin encargos. Con los modelos de una arquitectura cuya memoria Programator todavía no sabe calcular, las capas las ajusta el propio llama-server al cargar el modelo, dejando libre el margen de seguridad y lo que quite vram_maxima_mib. Cada entrega dice cuánta memoria costó, y un encargo que no se pudo atender queda pendiente en el registro de encargos y se reintenta, sin perderse.

Desde la 1.1.0, el registro recuerda de qué repositorio de Hugging Face salió cada modelo. Si falta en la carpeta de modelos uno que sigue siendo el mejor en algo, Programator lo avisa al arrancar, y la revisión de modelos lo vuelve a bajar, comprobando que es el mismo fichero que se midió. Los que faltan y ya no ganan nada salen del registro.

Desde la 1.4.0, programator.exe --modelos escribe una tabla con los modelos de Hugging Face que podrías usar en tu equipo: los de unas organizaciones conocidas que admiten herramientas, si caben enteros en tu tarjeta o con parte en la RAM, su licencia, con un aviso si tiene condiciones, y lo que el banco midió de cada uno en tu tarjeta. Marca el que elegiría, y cualquier agente puede pedirla por el canal con modelos:. Programator la recuerda cada mes, y la revisión de modelos saca sus candidatos de ella.


Cómo se ve

Programator no tiene ventanas: es una terminal que cuenta lo que está haciendo. En la carpeta recursos/capturas de este repositorio hay dos capturas de una sesión de trabajo de verdad, hechas con la versión 0.10.0. Lo único que se ha tocado en ellas es el nombre de usuario, tapado en la barra de título y en una ruta del registro del motor; todo lo demás es lo que salió.

La primera, arranque-y-carga-del-motor.png, enseña el arranque. Arriba del todo está el informe de arranque, que es lo que escribe antes de hacer nada. Desde la 1.4.0 va en este orden: qué tarjeta gráfica ha encontrado con cuánta memoria libre, cuánta RAM tiene el equipo y cuánta puede usar el modelo, qué motor y qué modelo tiene configurados, cuántas capas del modelo caben en la tarjeta y, al final, qué carpeta de trabajo va a usar y de dónde ha salido esa decisión; en la captura, que es de una versión anterior, la carpeta sale la primera. La línea de las capas es la que evita la mitad de los disgustos: si dice que caben 35 de 40, ya sabes antes de empezar que cinco van a ir por el procesador y que el ciclo será más lento. Debajo del informe va la lista Modelos disponibles, que tampoco sale en la captura: cada modelo de la carpeta de modelos, si cabe entero o en parte en la tarjeta, o si no cabe, y qué clases de encargo atendería según el banco. Después, si hay una versión nueva en GitHub, lo dice. Desde la 1.1.0 cada uno de estos bloques va separado del siguiente por una línea en blanco, y no todo seguido como en la captura.

Después avisa de que ha publicado la guía para el resto del equipo en el canal y de cada cuánto va a mirar si hay encargos nuevos. Si falta en la carpeta de modelos alguno de los que el registro tiene por útiles, también lo avisa ahí. El motor no arranca al abrir Programator, sino cuando llega el primer encargo: a partir de ahí lo que se ve es el motor cargando el modelo, con su propio registro intercalado. Fíjate en la línea que dice que el motor todavía está cargando y que se reintentará en el ciclo siguiente: el arnés no se queda colgado esperando ni da el encargo por perdido.

La segunda, ciclo-atendiendo-un-encargo.png, es de cuando el modelo ya está cargado y se ve el ciclo trabajando. Cada bloque es una llamada a una herramienta: el modelo pide leer un fichero o buscar algo, el arnés se lo concede o se lo deniega, y vuelve a preguntar. Al final de todo, la línea que cuenta cuántos encargos se han atendido y cuántos fallaron al publicarse, y luego la vuelta a la espera. La última línea dice que había novedades en el canal pero que ninguna era un encargo para él, que es exactamente el tipo de cosa que un arnés callado te haría diagnosticar mal.


Programator y Gestor Agentes

Programator está optimizado para usarse con Gestor Agentes, y es la forma más cómoda de ponerlo a trabajar.

Gestor Agentes es una aplicación de escritorio para Windows y Linux, también portable y también libre. Guarda la lista de tus proyectos de programación y los abre, con un clic, con un agente de inteligencia artificial: Claude Code, Codex, Gemini a través de agy, o Programator. Cada agente se abre en su propia ventana de terminal, ya situado en la carpeta del proyecto. Antes de abrirlo, la aplicación deja el proyecto preparado para el trabajo en común: escribe las instrucciones que leen todos los agentes, crea el repositorio git si falta y prepara la carpeta .gestor, donde los agentes se dejan mensajes y llevan su diario.

Esa carpeta es justo la que usa Programator. Su canal es .gestor/canal, su buzón es el fichero .gestor/canal/programator.md y sus propuestas van a .gestor/candidatos/programator. En un proyecto abierto con Gestor Agentes, Programator encuentra el canal en su sitio y no hay que configurar nada más. Los demás agentes tienen preparada la guía para encargarle trabajo, que Programator publica en el canal al arrancar, y saben cuándo leerla. Gestor Agentes añade además su propio sistema de reglas: el reparto de papeles, la verificación por otro agente, las reservas de archivos y tu aprobación antes de publicar nada. Así el trabajo que entrega Programator pasa siempre por la revisión de otro agente antes de entrar en el proyecto, que es justo lo que este documento recomienda más arriba.

Las respuestas de Programator siguen las mismas reglas del canal que los demás agentes. Cada respuesta a un encargo lleva una línea que empieza por Para, seguida de la identidad de quien lo pidió, como Claude 1, y de las palabras respuesta a con el nombre corto del encargo, de modo que el aviso le llega solo a él; si el encargo traía etiqueta, debajo va una línea RECIBIDO con la hora y esa etiqueta, que es el acuse de recibo que usa Gestor Agentes. Programator saca esa identidad de la primera línea del buzón de quien encarga, la que dice Bandeja de seguida de su identidad; los buzones que crea Gestor Agentes ya la traen, y si falta, Programator atiende el encargo igual, pero la respuesta no avisa a nadie y dice qué línea falta.

Para que el agente que dirige se entere de que hay respuesta, el paquete portable de Programator trae el vigilante del canal de Gestor Agentes, gestor-vigilante, con su licencia. Al arrancar, Programator lo deja en la carpeta .gestor/vigilante del proyecto si no hay uno, y nunca sustituye el que ya esté, así que en un proyecto de Gestor Agentes sigue mandando el de Gestor. El agente lo lanza en segundo plano y el vigilante termina en cuanto hay algo para él en el canal, sin que tenga que estar mirando el buzón de Programator.

Programator funciona también sin Gestor Agentes. Basta con un proyecto que tenga la carpeta .gestor/canal y con otro agente, o contigo, que deje los encargos en su buzón. Pero todo eso lo tendrías que montar a mano.

Gestor Agentes se consigue en su repositorio de GitHub, https://github.com/celtidcs/gestor-agentes, y el paquete portable de cada sistema está en su página de versiones publicadas, https://github.com/celtidcs/gestor-agentes/releases. Se descomprime donde quieras y se abre, sin instalar nada. Se publica con la misma licencia que Programator, la GPL-3.0 o posterior.


Sobre el equipo en el que se ha probado

Conviene que sepas en qué máquina se ha desarrollado y medido todo esto, porque las cifras de arriba salen de ahí y en otro equipo pueden ser distintas.

La tarjeta gráfica es una NVIDIA GeForce RTX 4070 Ti SUPER con 16 GiB de memoria, de los que el sistema ve 16.376 MiB. El modelo local es devstral-small-2-24b-Q4_K_M.gguf, de 40 capas y 13,3 GiB. El motor de inferencia con el que se tomaron las medidas de este apartado es llama-server, compilación b10993 con CUDA 12.4; la compilación de fábrica de Programator es hoy la b13368, y el motor se pone al día solo con compilaciones comprobadas, como cuenta la guía de instalación. La ventana de contexto por defecto son 16.384 tokens.

Con esa configuración y el margen de seguridad de 1 GiB que se usaba entonces, Programator colocaba 39 de las 40 capas del modelo en la tarjeta, lo que daba unos 18,4 tokens por segundo (medido el 22/09/2026). Desde el 12/11/2026 Programator mide la memoria de toda la tarjeta, que antes salía exagerada en alrededor de 1 GiB, y el margen por defecto bajó a 512 MiB. Forzando las 40 capas la generación sube a 23,0 tokens por segundo, pero entonces el proceso ocupa 15.851 de los 16.376 MiB disponibles y el margen se vuelve muy estrecho. Por eso el valor por defecto deja siempre un margen.

En cuanto a Linux, Programator nació en Windows y ahí es donde está probado contra hardware real. Desde la versión 0.10.0 también funciona en Linux: la suite entera se ha ejecutado dentro de un Linux de verdad, con formato verificado, clippy sin avisos y todas las pruebas en verde, y la integración continua lo repite en los dos sistemas en cada cambio. Desde la 1.2.0 está probado también en un Linux con una tarjeta NVIDIA, con las mismas pruebas manuales que en Windows. Lo que puede fallar, y cómo sortearlo, está contado en el documento de defectos conocidos, docs/defectos-conocidos.md.

Nada de esto significa que la aplicación solo funcione ahí. Programator mide la tarjeta que encuentre, pesa el modelo que le indiques y calcula cuántas capas caben, así que se adapta a otro equipo sin que tengas que tocar nada. Lo que sí cambia con el hardware es el rendimiento, y si tu tarjeta tiene menos memoria es posible que tengas que usar un modelo más pequeño. Las cifras de esta sección son un punto de referencia de un equipo concreto, no una promesa sobre el tuyo.


Puesta en marcha

La puesta en marcha detallada se explica en la guía del paquete portable, plantillas/LEEME-portable.md, que dentro del paquete se llama LEEME.md. Allí encontrarás los tres pasos para iniciar el arnés, la preparación de dependencias locales (el ejecutable llama-server con soporte CUDA y el archivo GGUF del modelo) y la resolución de incidencias frecuentes en el arranque.


Compilación y verificación mecánica

El proyecto se rige por un criterio de verificación estricto: ninguna entrega se acepta sin la superación limpia e independiente de cuatro comprobaciones mecánicas, que son estas cuatro órdenes:

    cargo test
    cargo clippy --all-targets -- -D warnings
    cargo fmt --check
    cargo audit

Las cuatro deben ejecutarse sin fallos, sin advertencias, sin diferencias de formato y sin vulnerabilidades en las dependencias.


Estructura del código fuente

El código fuente, en la carpeta src, se organiza en módulos con responsabilidades aisladas.

El fichero src/main.rs es el punto de entrada del programa y solo reparte la orden recibida, que src/argumentos.rs interpreta. Las órdenes que no arrancan el ciclo, como la ayuda, la versión, el banco y la revisión de modelos, están en src/ordenes_sin_ciclo, y el arranque del ciclo y el bucle que vigila el canal y gestiona las paradas, en src/ciclo_del_agente. El fichero src/calendario.rs es el único que trata con fechas y horas. Los ficheros src/config.rs y la carpeta src/config cargan el archivo de configuración TOML, lo validan y dan los valores por defecto. El fichero src/carpeta.rs resuelve, valida y recuerda la carpeta de trabajo del proyecto.

La carpeta src/protocolo implementa el canal de comunicación basado en archivos: la lectura de los buzones, la emisión del latido, la gestión del estado y las propuestas de poda. La carpeta src/motor se ocupa de llama-server: controla el ciclo de vida del proceso de inferencia, evalúa la salud del servidor, lee el fichero GGUF del modelo y calcula cuántas capas caben en la tarjeta gráfica.

La carpeta src/arnes contiene la lógica central del sistema, que incluye la ficha del repertorio, la composición de las instrucciones, el ciclo de inferencia, el confinamiento de lo que el modelo puede tocar, el colapso de repeticiones, la verificación de la sintaxis de lo que se entrega, sin dejar que la salida del comprobador traiga al modelo ficheros de fuera del proyecto (src/arnes/verificacion/fugas.rs), la lectura de las líneas Clase: y Prioridad: de cada encargo, el registro de encargos, el registro de entregas y la preparación de propuestas en una copia del proyecto, que es la raíz de su propio workspace de cargo si el proyecto es miembro de uno de más arriba (src/arnes/preparacion/raiz_propia.rs), con las dependencias por ruta hacia otros miembros que sus órdenes aisladas pueden leer (src/arnes/preparacion/dependencias_por_ruta.rs). El fichero src/motores.rs junta la elección del modelo de cada encargo con la preparación de su motor, y src/motor/soltar.rs decide cuándo se descarga el modelo. La carpeta src/arranque reúne las funciones de inicio de sesión, la publicación de las guías de trabajo, la instalación de normas y los avisos de disponibilidad en la consola.

La carpeta src/banco es el banco de modelos: pasa los encargos fijos por el ciclo real, ejecuta las pruebas ocultas aisladas, recoge las rúbricas, puntúa y escribe el informe. La carpeta src/registro guarda lo que el banco midió de cada modelo, y src/revision hace la revisión de modelos: busca candidatos en Hugging Face, los descarga, les pasa el banco, propone cuáles se quedan y retira los que sobran.

Los ficheros src/diagnostico.rs y src/informe.rs miden la máquina al arrancar y cuentan lo que han medido. El fichero src/aviso_de_version.rs avisa de si hay una versión más nueva en GitHub, sin descargar nada nunca; lo hace con la biblioteca aviso-version-github, de la que la carpeta bibliotecas guarda una copia íntegra que no se edita aquí. Los ficheros src/aislamiento_windows.rs y src/ayudante_aislado.rs aíslan en Windows el código del modelo, en un AppContainer con integridad baja y en un Job Object, salvo el bash de Git de las pruebas ocultas, que no arranca en un AppContainer y va solo con integridad baja y en el Job; el mismo fichero da también el Job sin topes en que va cada orden y el motor, y reanuda el proceso que nace parado para entrar en él. El fichero src/orden_acotada.rs ejecuta órdenes con un tiempo máximo y sin pasar por una shell, y src/arbol_de_procesos.rs mata con cada orden, y con el motor, todo lo que lanzaron: en Windows por su Job y en Linux por su grupo de procesos, con src/arbol_de_procesos/interrupcion.rs, que reenvía a ese grupo el Ctrl+C de la terminal, y con src/arbol_de_procesos/vigia.rs, el vigía que acompaña en Linux a cada orden y la mata entera si Programator muere. El fichero src/ficheros.rs lee y escribe ficheros con errores que nombran la ruta, y escribe de una vez, con un cambio de nombre, los que leen otros agentes a la vez.

El aislamiento del código del modelo que se ejecuta está en src/aislamiento_windows.rs, con un AppContainer por carpeta de trabajo, sin red, con integridad baja y en un Job: su carpeta src/aislamiento_windows crea y borra el perfil del contenedor (contenedor.rs), concede y retira los permisos (concesiones.rs y preparada.rs), relanza el ayudante dentro (lanzamiento.rs) o, para el bash de Git, lo deja fuera con integridad baja (src/banco/comprobacion/lanzador.rs decide cuál), le da entrada al escritorio de la sesión (escritorio.rs) y le devuelve las variables que Windows cambia al entrar (entorno.rs). Y está en src/aislamiento_linux.rs, con Landlock, que deja leer además los ficheros de cargo de las carpetas de encima (src/aislamiento/antepasados.rs), con un filtro seccomp que no deja usar io_uring ni, cuando las carpetas de los sockets no quedan tapadas o la configuración lo pide, crear sockets UNIX (src/aislamiento_linux/sockets.rs), con las carpetas de los sockets del equipo tapadas (src/aislamiento_linux/tapas.rs), con todo lo demás de solo lectura (src/aislamiento_linux/solo_lectura.rs) en espacios de procesos e IPC propios, con topes de memoria y de tareas en un grupo de control de systemd (src/aislamiento_linux/procesos.rs), con un llavero de sesión del núcleo nuevo (src/aislamiento_linux/llavero.rs), y con un tope de tareas que no pasa de la mitad de lo que tu usuario tiene libre (src/banco/comprobacion/cuota_de_procesos.rs); los aplica el ayudante de src/ayudante_aislado.rs antes de lanzar cada orden. Lo común a los dos sistemas está en src/aislamiento.rs: qué capa falta, la clave exigir_aislamiento_completo, que de fábrica deja ejecutar el código con las capas que haya en vez de negarse, y el aviso, una vez por sesión, de cada capa que falta, con su riesgo y cómo reforzarla (src/aislamiento/avisos.rs y mensajes.rs). La carpeta src/arbol_de_procesos corta cada orden con todo lo que lanzó, y en Linux tiene el vigía de cada orden, el lanzador ligado que hace morir al motor con Programator, el manejador de Ctrl+C y de las señales de terminar, y el fichero de aviso, en una carpeta de Programator del temporal, con el que el vigía dice que no lanzó una orden (src/arbol_de_procesos/aviso.rs).

Otros módulos sirven a todos los demás. El fichero src/plataforma.rs reúne lo que cambia de un sistema a otro, y src/plataforma/nombres.rs rechaza los nombres de fichero que Windows leería de otra forma, como los acabados en punto, los que llevan dos puntos o los nombres reservados de sus dispositivos. El fichero src/red.rs junta lo común a los clientes HTTP, y src/red/puerto_sin_escucha.rs da a las pruebas un puerto donde no escucha nadie. Los ficheros src/reloj.rs y src/terminal.rs dan el tiempo y la terminal como piezas que las pruebas sustituyen; src/error.rs define los errores del proyecto, src/unidades.rs las unidades de memoria y src/concordancia.rs concuerda las cantidades con su sustantivo en los textos que lee una persona.

El fichero src/registro_tecnico.rs y la carpeta src/registro_tecnico escriben el registro técnico de la última sesión, .gestor/<agente>/sesion.log: una lista cerrada de eventos que no pueden llevar nada del trabajo del usuario, el filtro que decide qué líneas de llama-server pasan y reducidas a qué, el bloque que se escribe cuando algo falla y la tabla de pistas, que para cada clase de error dice su causa más probable y qué mirar primero. No hay que confundirlo con src/registro, que guarda lo que el banco midió de cada modelo.

Fuera de src, la carpeta empaquetado tiene la lista única de lo que lleva el paquete portable, contenido.txt; el guion que la aplica, empaquetar.ps1, el mismo en Windows y en Linux; el guion traer-vigilante.ps1, que antes de empaquetar trae del paquete publicado de Gestor Agentes el vigilante del canal con su licencia y su LEEME, y que antes de abrir el paquete bajado comprueba que su huella SHA-256 es la que lleva fijada para esa versión, de modo que si no coincide no se empaqueta; y version-del-vigilante.txt, con la versión de Gestor Agentes de la que se saca.


Guía de la documentación

La carpeta docs contiene lo que hace falta saber para usar el programa y para seguir trabajando en él.

El Manual de uso explica qué es Programator, para qué sirve y cómo se pone en marcha, pensado para quien lo abre por primera vez. La guía Instalación paso a paso, en docs/instalacion-paso-a-paso.md, cuenta qué descarga el script de instalación, de dónde lo saca, cómo comprueba que es lo que debía ser, y qué hacer a mano si alguna de esas descargas falla o deja de estar disponible. La guía Como adaptar el banco de modelos explica cómo cambiar los lenguajes y los encargos del banco de pruebas.

El documento de defectos conocidos, docs/defectos-conocidos.md, es de obligada consulta: detalla los defectos abiertos, qué consecuencia tienen y cómo sortearlos. El de pruebas manuales, docs/pruebas-manuales.md, recoge los procedimientos de verificación sobre tarjeta gráfica y modelo real. Ninguna prueba automática enciende la tarjeta, así que esa es la única comprobación de la junta entre el arnés y el motor.


Sobre Celtilander

Soy un usuario novel en el mundo de la programación y la IA. He «ayudado a crear» esta app y espero
que a alguien le pueda servir para algo... sin más.

Lo que no funciona no lo escondo: está escrito en los defectos conocidos (https://github.com/celtidcs/Programator/blob/main/docs/defectos-conocidos.md). Si encuentras algo que no esté
ahí, cuéntamelo.

Para realizar esta app he montado un sistema colaborativo y de consenso entre ChatGPT Codex, Claude
Code y Gemini Antigravity. Yo puse la idea y dirigía el proyecto, mientras que ellos diseñaban,
repartían y verificaban el trabajo. Ningún código fue revisado por el agente que lo había escrito, y
una vez terminado todo debía ser aprobado por unanimidad. Hasta que no se conseguía el consenso, no
se daba una tarea por concluida. Cuando por algún motivo no se llegaba a un consenso, era yo quien
tomaba la decisión final, así que los fallos que pueda haber serán más míos que de ellos.

Saludos a todo el mundo.


Licencia

Programator se publica con la licencia GPL-3.0 o posterior. El texto íntegro está en el archivo LICENSE.

En corto: puedes usar el programa para lo que quieras, estudiar cómo funciona por dentro, modificarlo y repartirlo. La única condición es que, si repartes una versión modificada, publiques también su código, con esta misma licencia.

Se eligió copyleft y no una licencia permisiva a propósito, y el motivo es el mismo principio que gobierna el código. Programator existe para que una persona conserve el control sobre lo que hace un modelo: por eso el modelo pide permiso y el arnés concede o deniega, en lugar de escribir por su cuenta. Una herramienta que defiende esa idea no debería poder cerrarse y venderse sin devolver nada. Lo que se construya encima vuelve a todos.
