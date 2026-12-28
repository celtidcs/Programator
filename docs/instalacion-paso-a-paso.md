Instalación paso a paso, y qué hacer cuando algo no se puede descargar

Programator es un programa pequeño. Lo que ocupa son las dos piezas que necesita para funcionar y que no vienen con él: el motor de inferencia, que es el programa que de verdad ejecuta el modelo en la tarjeta gráfica, y el modelo en sí, que son unos trece gigas de fichero. Ninguna de las dos es nuestra, las dos viven en otros sitios de internet, y por eso hay un script que las trae.

Este documento cuenta qué hace ese script, paso por paso, y sobre todo qué hacer si alguno de esos pasos falla. Porque va a fallar alguna vez: las direcciones de internet cambian, los proyectos mueven sus ficheros y las conexiones se cortan. Lo importante es que cuando eso pase no te quedes con una carpeta inservible y sin saber por dónde seguir.


Lo primero, para quitarle hierro al asunto

Programator no está atado ni a ese motor ni a ese modelo. Las dos piezas se eligen en el fichero de configuración, en las claves binario y modelo de la sección [motor]. Cualquier compilación de llama.cpp que traiga llama-server y cualquier modelo en formato GGUF sirven, también los que se publican partidos en varios ficheros.

Eso significa que si una descarga falla, no te has quedado sin nada: te falta una pieza que puedes conseguir de otra forma y poner en su sitio. El peor caso no es «no funciona», es «hay que terminarlo a mano», y a mano son tres ficheros en dos carpetas.


Lo que hace falta antes de empezar

Una tarjeta gráfica NVIDIA con sus controladores instalados. Programator funciona sin ella, pero el modelo se ejecutaría en el procesador y tardaría tanto que no compensa. Con tarjetas de otras marcas hace falta una compilación distinta del motor, y eso se explica más abajo.

Unos veinte gigas libres en el disco: el modelo ocupa trece, el motor algo más de uno, y los paquetes comprimidos ocupan lo suyo mientras se descomprimen.

Una conexión que aguante una descarga larga. Trece gigas tardan lo que tarden, y si se corta, el script sabe continuar donde se quedó.


Cómo se lanza

En Windows, desde la carpeta de Programator, se escribe esta orden:

powershell -ExecutionPolicy Bypass -File preparar-portable.ps1

En Linux son estas dos, una detrás de otra:

    chmod +x preparar-portable.sh
    ./preparar-portable.sh

Los dos admiten dos opciones. Con -SinModelo en Windows, o --sin-modelo en Linux, se salta la descarga del modelo: sirve cuando ya tienes un GGUF en el disco y prefieres apuntar a él. Con -Rehacer o --rehacer se ponen otra vez el motor y el modelo de fábrica aunque ya estén, que es lo que se hace cuando se sospecha que un fichero se corrompió. El motor se cambia entonces por el de fábrica, sea cual sea el que hubiera. Lo que haya en la carpeta descargas, y el modelo si se quedó a medio bajar, no se tira: se comprueba, se aprovecha si está bien, se sigue si está a medias, y se borra y se vuelve a bajar si no cuadra. El modelo que ya está puesto sí se baja otra vez entero. Si lo que quieres rehacer es solo el motor, pon las dos opciones, y así no vuelves a bajar el modelo.

Si el script falla, no hace falta rehacer nada: arregla la causa y lánzalo otra vez con las mismas opciones. Si usas un modelo tuyo, no te olvides de la de saltarse el modelo, porque sin ella el script baja el de fábrica.

Se puede lanzar tantas veces como haga falta. Antes de descargar nada comprueba lo que ya está y se lo salta si es correcto. Si se cortó a mitad, la segunda vez continúa. Y el sitio que pide en el disco es solo el de lo que falta: con todo puesto, no pide ninguno.


Los tres pasos, uno por uno


Paso 1: el motor de inferencia

El motor es llama-server, del proyecto llama.cpp. Programator no lo lleva dentro: lo arranca como un programa aparte, le habla por HTTP en el puerto que diga la configuración, y lo mata al cerrarse.

Se descargan dos paquetes, y conviene entender por qué son dos. El primero trae el motor en sí, que son unos 390 MB en Windows. El segundo trae las bibliotecas de cálculo de NVIDIA, que son casi 400 MB más y que el motor necesita para hablar con la tarjeta. Van separados porque así los publica el proyecto llama.cpp, no porque nosotros los hayamos separado.

La compilación que se descarga no es la más reciente de llama.cpp, a propósito: es la de fábrica de esta versión de Programator, hoy la b13368, la de la versión estable de llama.cpp con la que se comprobó. Hay código del arnés que depende de detalles del motor (las opciones con que lo arranca, los errores que devuelve, las líneas que escribe), así que coger la última sin comprobar puede romper el arranque. El guion no lleva ese número escrito: lo lee del fichero motor/compatibles.toml, que va junto a él y es la lista de compilaciones de llama.cpp comprobadas con Programator. Allí están también el nombre exacto de cada paquete, su suma SHA-256 y su tamaño. Al terminar, el guion deja en herramientas/motor.toml qué compilación y qué variante ha instalado.

Que la compilación esté fijada ya no quiere decir que se quede así para siempre. Esa ficha, herramientas/motor.toml, es la que permite a Programator poner al día el motor por su cuenta: cuando se añade a la lista una compilación más nueva comprobada con tu versión de Programator, la descarga, la comprueba en tu equipo con tu modelo y solo la usa si pasa, dejando la anterior en herramientas/motor-anterior/ por si quieres volver con --motor-anterior. Lo decide la clave motor de la sección [actualizaciones], que viene en "automatico"; con "avisar" solo te lo dice y con "nunca" no consulta nada. El Manual de uso, en el repositorio de Programator (no viene en el paquete), lo cuenta entero. Lo fijado, por tanto, es que el motor solo cambia a compilaciones comprobadas, nunca a la última sin más.

Hay una diferencia entre sistemas que no es un error del script: en Windows la compilación publicada va contra CUDA 12.4 y en Linux contra la 12.8. Es lo que publica llama.cpp para cada uno. Tu controlador de NVIDIA tiene que ser igual o más nuevo que esa versión.

Los dos paquetes se descomprimen aparte, en herramientas/motor-preparacion/, y desde ahí todo lo que traen sube a herramientas/. Al terminar, ahí tiene que haber un fichero llamado llama-server.exe en Windows, o llama-server en Linux, junto a un montón de bibliotecas, y la carpeta motor-preparacion ya no está. Van todas sueltas al lado del motor porque es donde las busca. En Linux cada paquete trae lo suyo en una carpeta con su nombre, y el del motor trae además enlaces entre sus bibliotecas, que también suben.

El llama-server que hubiera es lo primero que se quita y el nuevo es lo último que llega. Así, si el script se corta mientras pone el motor, la siguiente vez no lo da por puesto: lanza el script otra vez y lo pone entero. Si lo que se había cortado era un cambio del motor de Programator (queda el fichero herramientas/motor-cambio.toml), el script no toca el motor, porque lo termina Programator al arrancar; con la opción de rehacer sí lo pone.

El motor usa las bibliotecas que encuentra a su lado, así que las de otra compilación no se pueden quedar ahí. Si en herramientas/ hay sueltas bibliotecas de llama.cpp que el motor nuevo no trae, el script las aparta en herramientas/motor-apartado/, con un número detrás si esa carpeta ya existe, y te lo dice. Las reconoce porque su nombre empieza por ggml, llama o mtmd, en Linux con lib delante. No las borra, por si las pusiste tú; si no las quieres, borra la carpeta. Los demás ficheros sueltos no los toca.

De las carpetas que haya en herramientas/, el script solo quita las que dejaba su versión anterior en Linux, y solo cuando vuelve a poner un motor que era suyo: las que empiezan por cudart-, y las que empiezan por llama- si dentro no hay más que enlaces a bibliotecas. No guardes nada tuyo en una que empiece por cudart-. Las demás, como motor-anterior, se quedan.

Para pasar de una versión anterior a esta, cierra Programator y pon el contenido del paquete nuevo encima de tu carpeta. En Windows, el zip se descomprime directamente en ella. En Linux, el paquete lo trae todo dentro de una carpeta con su nombre: copia lo que hay dentro, no la carpeta, o usa tar -xzf con el nombre del paquete, --strip-components=1 y -C con la ruta de tu carpeta. Tu programator.toml, el registro de modelos, lo que hay en herramientas/ y en modelos/, los encargos que hayas añadido al banco y sus resultados no vienen en el paquete y se quedan como están. Lo demás se sustituye: si has cambiado banco/banco.toml, alguno de los encargos que trae banco/encargos/ o algo de plantillas/, guarda antes una copia. Los encargos de serie que hubieras borrado vuelven.

En Linux, el script de las versiones anteriores dejaba en las carpetas de los paquetes los enlaces y las bibliotecas de CUDA, y el motor no arrancaba. Si lanzaste aquel, lanza el de ahora sin la opción de rehacer, y con --sin-modelo si usas un modelo tuyo: lo reconoce y cambia el motor entero por el de fábrica. Hay dos casos que no reconoce: que aquel se cortara mientras ponía el motor, en cualquiera de los dos sistemas, o que en Linux lo lanzaras con la opción de rehacer y ya tuvieras un motor, porque entonces dejaba el que había con la ficha del nuevo. Si el motor no arranca, o no es de la compilación que dice herramientas/motor.toml, lanza el de ahora con --rehacer --sin-modelo, que en Windows son -Rehacer -SinModelo.

En Linux, la carpeta de Programator tiene que estar en un disco que admita enlaces, como los que usa Linux. En uno con formato exFAT o FAT32, como muchos USB, los paquetes del motor no se pueden descomprimir, y el script te lo dice. Tampoco vale un disco montado con la opción noexec, que no deja ejecutar programas. Si herramientas/llama-server es un enlace tuyo a un motor que está en otro sitio, el script no toca ese fichero; si le falta el permiso de ejecución, te avisa para que se lo pongas tú. En Windows, la ruta de la carpeta no puede llevar corchetes, porque PowerShell los toma por comodines; el script también te lo dice.


Paso 2: el modelo

El modelo que se descarga es Devstral Small 2 24B, cuantizado a Q4_K_M, del repositorio unsloth/Devstral-Small-2-24B-Instruct-2512-GGUF en Hugging Face. Son 14.334.446.752 bytes exactos, trece gigas y pico.

Es el modelo con el que se han medido las cifras que cuentan el README del repositorio y el de la carpeta evaluacion: las notas por tipo de tarea, la velocidad y lo que salió de la prueba de uso real. Si pones otro, esas cifras dejan de aplicarte y tendrás que medir las tuyas, que para eso está el banco de pruebas.

El fichero se guarda con un nombre más corto, devstral-small-2-24b-Q4_K_M.gguf, porque es el que trae escrito el fichero de configuración de ejemplo.


Paso 3: la configuración

Si no existe un programator.toml, se crea copiando programator.ejemplo.toml. Si ya existe, no se toca: ese fichero es tuyo y probablemente lo has ajustado.

El de ejemplo viene comentado clave a clave, y trae dos cosas que conviene mirar antes de arrancar. La primera es la sección [carpeta], que trae comentada una ruta de proyecto ficticia: tal como viene, el programa te pregunta la carpeta al arrancar, y si quieres que vaya sola a la tuya, descomenta la clave ruta y pon tu ruta en ella. La segunda es la clave binario de la sección [motor], que dice herramientas/llama-server, sin extensión: Programator le añade la de los ejecutables de tu sistema, así que el mismo fichero vale en Windows y en Linux y no tienes que cambiarla.


Y al final, la comprobación

El script termina lanzando programator.exe --diagnostico en Windows, o ./programator --diagnostico en Linux, que no arranca el ciclo de trabajo: solo mira la máquina y cuenta lo que ve. Si en la línea que dice «Encaje» aparece cuántas capas del modelo caben en tu tarjeta, está todo en su sitio.


Cómo se verifica que lo descargado es lo que debía ser

Cada pieza se comprueba dos veces. Primero por tamaño, que es instantáneo y caza los cortes de conexión. Después por su suma SHA-256, que es una huella del contenido: si cambia un solo byte, la huella cambia entera.

Las sumas de los paquetes del motor no están en el script: salen, junto con su nombre y su tamaño, de la entrada de esa compilación en motor/compatibles.toml. La del modelo sí está escrita en el propio script, arriba del todo, con nombre y comentario. Puedes comprobarlas tú mismo en cualquier momento. En Windows, con esta orden:

Get-FileHash -Algorithm SHA256 modelos\devstral-small-2-24b-Q4_K_M.gguf

Y en Linux, con esta otra:

sha256sum modelos/devstral-small-2-24b-Q4_K_M.gguf

Si la suma no cuadra, el script descarta el fichero y lo vuelve a descargar en vez de seguir adelante. Hace lo mismo cuando continúa una descarga que estaba a medias y al terminar no cuadra: la baja otra vez desde cero, una sola vez. Un modelo corrompido no falla al descargarse: falla mucho después, con un error del motor que no apunta a la causa.


Qué hacer cuando algo no se puede descargar

Aquí está lo que importa de este documento.

Cuando el script no puede traer una pieza, no se limita a fallar. Escribe qué fichero necesitaba, de qué dirección lo intentaba sacar, cuántos bytes tiene que pesar, cuál es su suma y en qué carpeta hay que dejarlo. Con eso puedes hacerlo tú a mano y volver a lanzar el script con las mismas opciones, que se saltará lo que ya esté bien.


Si falla la descarga pero la dirección sigue existiendo

Suele ser la conexión. Vuelve a lanzar el script con las mismas opciones: continúa donde se quedó, no empieza de cero.

Si se repite, descarga el fichero con el navegador desde la dirección que te ha dado el script, déjalo en la carpeta que te ha indicado y vuelve a lanzarlo. Al encontrarlo, lo verificará y seguirá.


Si la dirección del motor ya no existe

El proyecto llama.cpp publica una versión por cada compilación, así que son miles. No las borra (hemos comprobado que conserva las de hace más de un año), pero podría cambiar de criterio.

Si eso pasa, ve a https://github.com/ggml-org/llama.cpp/releases y busca una compilación para tu sistema con CUDA. Los nombres de los ficheros siguen siempre el mismo patrón: uno que empieza por «llama-» y otro que empieza por «cudart-», los dos con «win-cuda» o «ubuntu-cuda» en el nombre y con «x64» al final, justo antes de la extensión. Necesitas los dos. Descomprímelos dentro de herramientas/ y comprueba que llama-server queda en la raíz de esa carpeta. En Linux cada paquete crea su propia carpeta: mueve a la raíz de herramientas/ todo lo que hay en las dos, también los enlaces, porque sin ellos el motor no arranca, y sin las bibliotecas del segundo no usa la tarjeta.

Ojo con una cosa, y es el motivo de que el motor solo cambie a compilaciones comprobadas: una compilación mucho más nueva puede haber cambiado el nombre o la forma de alguna opción de la línea de órdenes, y entonces el motor arranca y muere. Lo mejor es coger una compilación de la lista motor/compatibles.toml, que trae los nombres exactos de sus paquetes. Si coges otra, antes de usarla pásale la orden programator --comprobar-motor seguida del ejecutable de llama-server y del fichero del modelo: lo arranca con las mismas opciones que usa Programator, mira en orden lo que Programator necesita de él y dice en qué punto falla, con un enlace para avisar al autor. Fíjate también en que, puesta a mano, sin la ficha herramientas/motor.toml, Programator no la pondrá al día: solo avisará de que hay una comprobada más nueva. Si aun así el motor no arranca, compara las opciones con las que Programator lanza el motor con la ayuda de tu versión, que se ve con la orden llama-server --help, y verás enseguida cuál es la que estorba. Programator no escribe esa orden en la terminal, pero las opciones que pasa siempre son estas: --model, --host, --cors-origins, --port, --n-gpu-layers, --fit, --ctx-size, --parallel, --flash-attn, --cache-type-k, --cache-type-v y --jinja. Cuando es Programator quien decide las capas, pasa --fit off; cuando las deja al ajuste de llama-server, pasa --n-gpu-layers auto, --fit on y además --fit-target con la memoria que tiene que quedar libre. Su valor sale de la sección [motor]; el de --flash-attn, por ejemplo, de la clave flash_attn, que viene en on. Si configuras el reparto de memoria entre la tarjeta y la CPU, se añaden además las que correspondan de --n-cpu-ffn, --n-cpu-moe, --override-tensor, --no-kv-offload y --load-mode. La clave de acceso no va en la línea de órdenes: el motor la recibe en la variable de entorno LLAMA_API_KEY.


Si la dirección del modelo ya no existe

Esta es la más fácil de resolver, porque el modelo es intercambiable.

Busca en Hugging Face cualquier GGUF que te quepa en la tarjeta. Lo que hace falta es que sea formato GGUF, que esté cuantizado a algo que quepa (con 16 GiB de tarjeta, un modelo de 24.000 millones de parámetros en Q4_K_M entra justo) y que sea un modelo entrenado para instrucciones, no uno base.

Déjalo en modelos/ con el nombre que quieras y apunta a él desde programator.toml, con estas dos líneas:

    [motor]
    modelo = "modelos/el-que-hayas-elegido.gguf"

Si el modelo está partido en varios ficheros, con nombres acabados en -00001-of-00003.gguf y así, descárgalos todos, déjalos juntos en modelos/ con el nombre que traen y pon en esa línea el de la primera parte. Si cambias los nombres o falta uno, el modelo no se carga.

Y ya está. Lo único que pierdes es que las cifras medidas que cuentan los README dejan de aplicarte, porque están medidas con otro modelo.


Si tu tarjeta no es NVIDIA

El script descarga compilaciones con CUDA, que es de NVIDIA. Si tienes una AMD o una Intel, el proyecto llama.cpp publica otras variantes en la misma página de versiones: las que llevan «rocm» en el nombre para AMD, «sycl» para Intel, y «vulkan» como opción genérica que funciona en casi todo aunque rinda menos.

Descarga la que te corresponda, descomprímela en herramientas/, con llama-server y todo lo demás en la raíz de esa carpeta, y lanza el script como siempre, sin -Rehacer ni --rehacer: al ver que llama-server ya está, se salta el motor y se ocupa solo del resto.

Hay una limitación que conviene saber: Programator mide la tarjeta preguntando a nvidia-smi, que solo existe con controladores de NVIDIA. En Windows, si nvidia-smi no contesta, pregunta al sistema gráfico, que funciona con cualquier tarjeta pero solo ve la memoria que tiene a su alcance el propio Programator, no lo que ocupan otros programas. En Linux no hay esa segunda vía, así que con una tarjeta de otra marca no podrá medir. Si no puede medir, no podrá decidir cuántas capas caben, así que tendrás que fijarlo tú cambiando capas_gpu de "auto" a un número en programator.toml. Empieza bajo y ve subiendo hasta que el motor se queje.


Si no tienes curl ni wget

En Windows, curl.exe viene con el sistema desde la versión 1803 de Windows 10. Si no está, descarga los ficheros con el navegador y déjalos donde el script te indique.

En Linux, instala uno de los dos con el gestor de paquetes de tu distribución. Casi todas traen alguno de fábrica.


Si prefieres hacerlo todo a mano

No hace falta el script para nada. Esto es lo que tiene que haber cuando termina, y puedes construirlo tú:

    programator.exe            (o «programator» en Linux)
    programator.toml
    plantillas/
    herramientas/
        llama-server.exe       (o «llama-server»)
        ggml-cuda.dll          y el resto de bibliotecas del paquete
    modelos/
        devstral-small-2-24b-Q4_K_M.gguf
    vigilante/                 (opcional)
        gestor-vigilante.exe   (o «gestor-vigilante» en Linux)
        Licencia.txt
        LEEME.txt
    banco/                     (opcional)
        banco.toml
        encargos/

Las dos carpetas, herramientas/ y modelos/, se llaman así porque es lo que dice el fichero de configuración de ejemplo. Si prefieres otros nombres u otras rutas, cambia las claves binario y modelo de la sección [motor] y colócalas donde quieras: se admiten rutas absolutas.

Las dos últimas son opcionales y vienen en el paquete portable, así que, si montas la carpeta a mano, puedes copiarlas de él. La carpeta vigilante/ trae el vigilante del canal de Gestor Agentes, que Programator deja al arrancar en la carpeta .gestor/vigilante del proyecto si allí no hay uno; sin ella Programator arranca igual, lo dice en la terminal, y el agente que dirige tendrá que mirar el buzón de Programator de vez en cuando para enterarse de sus respuestas. La carpeta banco/ es el banco de modelos, con su configuración y sus encargos, y solo hace falta para medir modelos con la orden --banco, que recibe su ruta; para trabajar como ayudante en un proyecto no se usa.


Cuando termine

La carpeta descargas/ guarda los paquetes comprimidos del motor. Se puede borrar sin más: solo sirve para no tener que volver a bajarlos si algún día rehaces la instalación.

A partir de ahí, la puesta en marcha está contada en plantillas/LEEME-portable.md (en el paquete portable, LEEME.md), las limitaciones que conviene conocer antes de usarlo en serio están en el documento docs/defectos-conocidos.md (en el paquete portable, DEFECTOS-CONOCIDOS.md), y las comprobaciones que hay que hacer a mano porque ninguna prueba automática enciende la tarjeta están en docs/pruebas-manuales.md, que no viene en el paquete y está en el repositorio.
