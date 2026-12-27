#!/usr/bin/env bash
# Prepara la carpeta portable de Programator en Linux: descarga el motor de inferencia y el
# modelo, los coloca donde el programa los espera y comprueba que todo cuadra.
#
# Lo que hace, en una frase: lo que tendrias que hacer tu a mano, pero sin equivocarte de version
# ni dejarte un fichero a medias.
#
# Lo que NO hace: no toca nada fuera de esta carpeta, no instala paquetes y no pide permisos de
# administrador. Si borras la carpeta, no queda rastro.
#
# Si algo falla, el script te dice que fichero necesitaba, de donde lo intentaba sacar, cuanto
# tiene que pesar y donde dejarlo. Con eso puedes terminar la instalacion a mano. El documento
# «docs/instalacion-paso-a-paso.md» lo explica entero.
#
# Uso:  ./preparar-portable.sh [--sin-modelo] [--rehacer]
#
#   --sin-modelo  No baja el modelo. Sirve si ya tienes un GGUF y prefieres apuntar a el.
#   --rehacer     Pone otra vez el motor de fabrica, y el modelo aunque ya este. Lo que haya en
#                 «descargas/» o a medias se comprueba y se aprovecha si esta bien.

set -u

SIN_MODELO=0
REHACER=0
# Donde «descargar» deja el motivo del fallo, para que «asegurar_pieza» lo cuente sin tener
# que capturar su salida. Capturarla obligaba a desviar la barra de progreso a «/dev/tty»,
# que no existe cuando el script se ejecuta sin una terminal delante: el propio script se
# convertia entonces en la causa del fallo que decia explicar.
CAUSA=""
for argumento in "$@"; do
    case "$argumento" in
        --sin-modelo) SIN_MODELO=1 ;;
        --rehacer)    REHACER=1 ;;
        *)
            echo "No entiendo «$argumento». Se admiten «--sin-modelo» y «--rehacer»."
            exit 1
            ;;
    esac
done

# ---------------------------------------------------------------------------------------------
# LO QUE SE VA A DESCARGAR
#
# Todo lo que puede cambiar de una version a otra esta aqui arriba, con nombre y comentario, y no
# escondido en mitad del script.
# ---------------------------------------------------------------------------------------------

# La compilacion de llama.cpp que se instala no se escribe aqui: es la que nombra «fabrica» en
# «motor/compatibles.toml», la lista de compilaciones comprobadas con Programator, junto con sus
# paquetes, sus sumas y sus tamanos. Programator lee el mismo fichero, asi que los dos no pueden
# discrepar.
LISTA_DE_COMPILACIONES="motor/compatibles.toml"

# La variante que instala este guion. Ojo a una diferencia con Windows: alli la compilacion
# publicada va contra CUDA 12.4 y aqui contra la 12.8. No es una incoherencia del script, es lo que
# publica llama.cpp para cada sistema. Tu controlador tiene que ser igual o mas nuevo que esa
# version. Son dos paquetes: el motor y la biblioteca de calculo de NVIDIA, que va aparte.
VARIANTE_DEL_MOTOR="linux-cuda-12.8-x64"

# Donde se publican los paquetes de cada compilacion de llama.cpp.
PUBLICACIONES_DE_LLAMA="https://github.com/ggml-org/llama.cpp/releases/download"

# Lo que se anota junto al motor instalado: que compilacion y que variante son. Programator lo lee
# para saber si el motor es suyo y si hay otro mas nuevo.
NOMBRE_DE_LA_FICHA_DEL_MOTOR="motor.toml"

# Dentro de «herramientas/», donde se desempaqueta el motor antes de ponerlo. Se borra al acabar: si
# esta, el guion se corto. Programator conoce este nombre y no toca el motor mientras falte.
CARPETA_DE_LA_PREPARACION="motor-preparacion"

# Dentro de «herramientas/», donde se apartan las bibliotecas de llama.cpp que habia y que el motor
# nuevo no trae. Como toda «motor-*», este guion no la vuelve a mirar.
CARPETA_DE_LO_APARTADO="motor-apartado"

# La marca de Programator de que un cambio del motor se quedo a medias. Lo termina el al arrancar.
MARCA_DE_UN_CAMBIO="motor-cambio.toml"

# Hasta que profundidad se busca, dentro de «herramientas/», lo que dejaba abajo el guion viejo: el
# paquete de Linux trae el motor en una subcarpeta. La misma con que lo busca Programator.
PROFUNDIDAD_DE_LA_BUSQUEDA=4

# El modelo con el que se ha medido todo lo que dice la carpeta «evaluacion». Programator no esta
# atado a el: cualquier GGUF vale, y se elige en «[motor] modelo» del TOML.
MODELO_NOMBRE="Devstral-Small-2-24B-Instruct-2512-Q4_K_M.gguf"
MODELO_URL="https://huggingface.co/unsloth/Devstral-Small-2-24B-Instruct-2512-GGUF/resolve/main/${MODELO_NOMBRE}"
MODELO_SHA="d14ba9edee1bb4c4996a726deb81e49ae81800a3216f0774634238c380aee496"
MODELO_BYTES=14334446752
# Se guarda con un nombre mas corto, que es el que trae escrito el TOML de ejemplo.
MODELO_DESTINO="devstral-small-2-24b-Q4_K_M.gguf"

# Margen de disco que se exige por encima de lo que ocupan las descargas.
MARGEN_DE_DISCO_GIB=3
# Cuantas veces lo que pesan los paquetes del motor se cuenta que ocupa el motor descomprimido. Los
# mirados el 27/12/2026 ocupan 1,4 veces lo que pesan; se redondea hacia arriba.
VECES_EL_PESO_DEL_MOTOR=2

# Segundos que se espera a que conteste «nvidia-smi», que con el controlador estropeado puede no volver
# nunca. Los mismos que espera Programator.
TOPE_DE_NVIDIA_SMI_S=10

# El codigo con que termina «curl» si el servidor no deja reanudar una descarga.
CURL_NO_PUEDE_REANUDAR=33

# ---------------------------------------------------------------------------------------------
# UTILIDADES
# ---------------------------------------------------------------------------------------------

# Lee de la lista de compilaciones la de fabrica y sus paquetes de esta variante. Deja la
# compilacion en VERSION_DEL_MOTOR y los paquetes en PAQUETES_NOMBRE, PAQUETES_SHA y
# PAQUETES_BYTES.
#
# La lista es TOML, pero escrita a proposito para poder leerla linea a linea sin un lector de TOML:
# cada clave que importa va en su linea, como «clave = "valor"» o «clave = numero». Termina con 1
# si falta algo, para que el guion se pare en vez de descargar a ciegas.
leer_compilacion_de_fabrica() {
    local ruta="$1" variante="$2"
    [ -f "$ruta" ] || return 1
    local re_compilacion='^[[:space:]]*\[\[compilacion\]\][[:space:]]*$'
    local re_paquete='^[[:space:]]*\[\[compilacion\.paquete\]\][[:space:]]*$'
    local re_clave='^[[:space:]]*([a-z0-9_]+)[[:space:]]*=[[:space:]]*("([^"]*)"|([0-9]+))[[:space:]]*$'
    local re_huella='^[0-9a-fA-F]{64}$'
    local re_numero='^[0-9]+$'
    local fabrica="" version="" seccion="raiz" linea clave valor actual=-1 i
    local -a de_version=() de_variante=() de_nombre=() de_sha=() de_bytes=()
    while IFS= read -r linea || [ -n "$linea" ]; do
        linea="${linea%$'\r'}"
        if [[ $linea =~ $re_compilacion ]]; then
            seccion="compilacion"
            version=""
            continue
        fi
        if [[ $linea =~ $re_paquete ]]; then
            seccion="paquete"
            actual=${#de_version[@]}
            de_version+=("$version")
            de_variante+=("")
            de_nombre+=("")
            de_sha+=("")
            de_bytes+=("")
            continue
        fi
        [[ $linea =~ $re_clave ]] || continue
        clave="${BASH_REMATCH[1]}"
        valor="${BASH_REMATCH[3]}${BASH_REMATCH[4]}"
        case "$seccion:$clave" in
            raiz:fabrica)          fabrica="$valor" ;;
            compilacion:version)   version="$valor" ;;
            paquete:variante)      de_variante[actual]="$valor" ;;
            paquete:nombre)        de_nombre[actual]="$valor" ;;
            paquete:sha256)        de_sha[actual]="$valor" ;;
            paquete:bytes)         de_bytes[actual]="$valor" ;;
        esac
    done < "$ruta"
    [ -n "$fabrica" ] || return 1

    PAQUETES_NOMBRE=()
    PAQUETES_SHA=()
    PAQUETES_BYTES=()
    for i in "${!de_version[@]}"; do
        if [ "${de_version[i]}" != "$fabrica" ] || [ "${de_variante[i]}" != "$variante" ]; then
            continue
        fi
        [[ ${de_sha[i]} =~ $re_huella ]] || return 1
        [[ ${de_bytes[i]} =~ $re_numero ]] || return 1
        [ "${de_bytes[i]}" -gt 0 ] || return 1
        case "${de_nombre[i]}" in ""|*/*|*\\*|*..*) return 1 ;; esac
        PAQUETES_NOMBRE+=("${de_nombre[i]}")
        PAQUETES_SHA+=("$(printf '%s' "${de_sha[i]}" | tr 'A-F' 'a-f')")
        PAQUETES_BYTES+=("${de_bytes[i]}")
    done
    [ "${#PAQUETES_NOMBRE[@]}" -gt 0 ] || return 1
    VERSION_DEL_MOTOR="$fabrica"
}

titulo() { printf '\n=== %s ===\n' "$1"; }
bien()   { printf '  %s\n' "$1"; }
nota()   { printf '  %s\n' "$1"; }
aviso()  { printf '  %s\n' "$1"; }
alto()   { printf 'ALTO: %s\n' "$1" >&2; }

# Dice que hacer a mano con un fichero que el script no ha podido traer.
explicar_descarga_manual() {
    local nombre="$1" url="$2" bytes="$3" sha="$4" carpeta="$5" causa="$6"
    cat <<FIN

  NO SE PUDO CONSEGUIR: $nombre
  Causa: $causa

  Que hacer a mano:
    1. Abre esta direccion en el navegador, o usa «wget»:
       $url
    2. Comprueba que el fichero pesa exactamente $bytes bytes.
    3. Dejalo en:  $carpeta
    4. Vuelve a lanzar este script con las mismas opciones: se saltara lo que ya este bien.

    Su suma SHA-256, por si quieres comprobarla:
       $sha
    En la terminal:  sha256sum <fichero>

  Si la direccion ya no existe, el documento de instalacion explica de donde sacar un
  sustituto y que hace falta que cumpla. Es «INSTALACION.md» si vienes del paquete, o
  «docs/instalacion-paso-a-paso.md» si has clonado el repositorio.

FIN
}

# Traduce el codigo con el que termino «curl» a una frase que se entienda.
#
# Un «codigo 22» no le dice nada a nadie. Saber que el servidor contesto que ese fichero ya no
# existe, en cambio, te manda derecho a la parte del documento que explica de donde sacar un
# sustituto. Los codigos son los que documenta el propio curl.
explicar_codigo_de_curl() {
    case "$1" in
        6)  echo "no se pudo resolver el nombre del servidor: parece que no hay conexion, o un DNS que no responde" ;;
        7)  echo "no se pudo conectar con el servidor: puede ser un cortafuegos, un proxy o que el servidor este caido" ;;
        22) echo "el servidor contesto con un error. Lo mas probable es que ese fichero ya no este en esa direccion" ;;
        23) echo "fallo al escribir en el disco: comprueba el espacio libre y los permisos de esta carpeta" ;;
        28) echo "se agoto el tiempo de espera: la conexion es demasiado lenta o se ha quedado parada" ;;
        35) echo "fallo al establecer la conexion segura: revisa la fecha y hora del sistema, y si hay un proxy de por medio" ;;
        56) echo "la conexion se corto mientras se recibian los datos" ;;
        60) echo "no se pudo verificar el certificado del servidor: suele pasar detras de un proxy corporativo" ;;
        *)  echo "«curl» termino con el codigo $1" ;;
    esac
}

# Los bytes que tiene un fichero; cero si no esta.
peso_de() {
    if [ -f "$1" ]; then stat -Lc%s "$1"; else echo 0; fi
}

# Los bytes que suman los ficheros de una carpeta; cero si no esta.
peso_de_la_carpeta() {
    local dicho=""
    [ ! -d "$1" ] || dicho=$(du -sb "$1" 2>/dev/null | cut -f1)
    echo "${dicho:-0}"
}

# Los bytes que faltan por bajar de un fichero que tiene que pesar los que se dan. Uno que pesa de mas se
# borra antes de bajarlo, asi que no hace falta mas sitio que el que ya ocupa.
lo_que_falta_de() {
    local falta=$(($2 - $(peso_de "$1")))
    if [ "$falta" -gt 0 ]; then echo "$falta"; else echo 0; fi
}

# Comprueba que un fichero es el que decimos que es: primero el peso, que es instantaneo, y solo
# despues la suma, que en trece gigas tarda un rato. Uno que pesa de menos se deja, por si se puede
# reanudar; uno que pesa de mas o cuya suma no cuadra se borra, porque reanudar no lo arreglaria. Si la
# suma no se puede calcular no se sabe como esta: el guion para y no lo borra.
es_el_fichero_correcto() {
    local ruta="$1" bytes="$2" sha="$3" nombre="$4"
    [ -f "$ruta" ] || return 1
    local tamano
    tamano=$(peso_de "$ruta")
    if [ "$tamano" -lt "$bytes" ]; then
        nota "«$nombre» esta a medias: $tamano de $bytes bytes."
        return 1
    fi
    if [ "$tamano" -gt "$bytes" ]; then
        nota "«$nombre» pesa $tamano bytes y deberia pesar $bytes. Se borra."
        rm -f "$ruta"
        return 1
    fi
    nota "Comprobando la suma de «$nombre»... (en ficheros grandes tarda un poco)"
    local calculada
    if ! calculada=$(sha256sum "$ruta"); then
        alto "no se ha podido calcular la suma de «$nombre». El fichero no se borra. Mira si el disco"
        alto "falla o si no tienes permiso para leerlo, y vuelve a lanzar el script con las mismas"
        alto "opciones."
        exit 1
    fi
    if [ "${calculada%% *}" != "$sha" ]; then
        nota "La suma no cuadra. Se borra."
        rm -f "$ruta"
        return 1
    fi
    return 0
}

# Descarga reanudando si se corto. Se prefiere «curl» y se acepta «wget»: en una instalacion
# minima puede faltar uno de los dos, pero rara vez los dos.
descargar() {
    local url="$1" destino="$2" bytes="$3"
    printf '  Descargando %s...\n' "$(basename "$destino")"
    printf '  (son %s GiB; si se corta, vuelve a lanzar el script con las mismas opciones y sigue)\n' \
        "$(awk "BEGIN {printf \"%.2f\", $bytes/1073741824}")"
    if command -v curl >/dev/null 2>&1; then
        # «-C -» reanuda donde se quedo, «-L» sigue redirecciones y «--fail» convierte un 404 en
        # un error de verdad en vez de guardar la pagina de error como si fuera el fichero.
        local codigo=0
        curl -L --fail -C - --progress-bar -o "$destino" "$url" || codigo=$?
        if [ "$codigo" -eq "$CURL_NO_PUEDE_REANUDAR" ]; then
            nota "El servidor no deja reanudar. Se descarga desde cero."
            rm -f "$destino"
            codigo=0
            curl -L --fail --progress-bar -o "$destino" "$url" || codigo=$?
        fi
        [ "$codigo" -ne 0 ] || return 0
        CAUSA=$(explicar_codigo_de_curl "$codigo")
        return 1
    fi
    if command -v wget >/dev/null 2>&1; then
        wget --continue --output-document="$destino" "$url" && return 0
        CAUSA="«wget» termino con el codigo $?"
        return 1
    fi
    CAUSA="no se encontro ni «curl» ni «wget»; instala uno de los dos"
    return 1
}

# Trae una pieza si hace falta: la salta si ya esta bien, la descarga si no, y verifica siempre.
#
# Si se reanuda una que estaba a medias y el resultado no cuadra, lo que habia estaba mal, y se descarga
# una vez mas, desde cero. Una descarga que termina y no cuadra no se queda: reanudarla no la arreglaria.
asegurar_pieza() {
    local nombre="$1" url="$2" sha="$3" bytes="$4" carpeta="$5"
    local destino="$carpeta/$nombre" quedan=1

    if es_el_fichero_correcto "$destino" "$bytes" "$sha" "$nombre"; then
        bien "«$nombre» ya estaba y es correcto. Se salta."
        return 0
    fi
    [ "$(peso_de "$destino")" -eq 0 ] || quedan=2

    while [ "$quedan" -gt 0 ]; do
        CAUSA=""
        if ! descargar "$url" "$destino" "$bytes"; then
            explicar_descarga_manual "$nombre" "$url" "$bytes" "$sha" "$carpeta" \
                "${CAUSA:-fallo de red}"
            return 1
        fi
        if es_el_fichero_correcto "$destino" "$bytes" "$sha" "$nombre"; then
            bien "«$nombre» descargado y verificado."
            return 0
        fi
        rm -f "$destino"
        quedan=$((quedan - 1))
    done
    explicar_descarga_manual "$nombre" "$url" "$bytes" "$sha" "$carpeta" \
        "el fichero descargado no coincide con lo esperado"
    return 1
}

# Si al motor de «herramientas/», que puso este guion o Programator, le faltan ficheros de sus
# paquetes: las bibliotecas de CUDA, que ni la version anterior del guion ni Programator 1.6.0 subian,
# o los enlaces que aquella dejaba en una subcarpeta y llevan a una biblioteca que si subio. Sin la
# ficha, el motor lo puso la persona y no se mira. Las carpetas «motor-*» son de Programator.
le_faltan_ficheros() {
    local ruta nombre
    [ -f "$HERRAMIENTAS/$NOMBRE_DE_LA_FICHA_DEL_MOTOR" ] || return 1
    if [ -e "$HERRAMIENTAS/libggml-cuda.so" ] &&
        [ -z "$(find "$HERRAMIENTAS" -maxdepth 1 -name 'libcudart.so*' -print -quit)" ]; then
        return 0
    fi
    while IFS= read -r -d '' ruta; do
        nombre=$(basename "$ruta")
        [ ! -e "$HERRAMIENTAS/$nombre" ] || continue
        [ ! -e "$HERRAMIENTAS/$(basename "$(readlink "$ruta")")" ] || return 0
    done < <(find "$HERRAMIENTAS" -mindepth 2 -maxdepth "$PROFUNDIDAD_DE_LA_BUSQUEDA" \
        -not -path "$HERRAMIENTAS/motor-*" -type l -name '*.so*' -print0)
    return 1
}

# Dice que hay que hacer con el motor, sin tocar nada:
#   poner           no hay, o se rehace;
#   reparar         al que hay le faltan ficheros;
#   dejar           el que hay vale;
#   de-programator  falta porque Programator lo estaba cambiando, y lo termina el.
decidir_sobre_el_motor() {
    if [ "$REHACER" -eq 1 ]; then
        echo poner
    elif [ -f "$HERRAMIENTAS/llama-server" ]; then
        if le_faltan_ficheros; then echo reparar; else echo dejar; fi
    elif [ -e "$HERRAMIENTAS/$MARCA_DE_UN_CAMBIO" ] &&
        [ ! -d "$HERRAMIENTAS/$CARPETA_DE_LA_PREPARACION" ]; then
        echo de-programator
    else
        echo poner
    fi
}

# Si con lo decidido se va a poner el motor de fabrica.
hay_que_poner_el_motor() {
    [ "$SOBRE_EL_MOTOR" = poner ] || [ "$SOBRE_EL_MOTOR" = reparar ]
}

# Cuenta lo decidido sobre el motor. Si el que hay vale, quita lo que quedara de una preparacion cortada
# antes de cambiarlo y le pone el permiso si le falta.
atender_el_motor_que_hay() {
    case "$SOBRE_EL_MOTOR" in
        reparar)
            aviso "Al motor de «herramientas/» le faltan ficheros de sus paquetes. Se cambia entero por"
            aviso "el de fabrica, $VERSION_DEL_MOTOR."
            ;;
        dejar)
            rm -rf "$HERRAMIENTAS/$CARPETA_DE_LA_PREPARACION"
            bien "«herramientas/llama-server» ya esta. Se salta el motor entero."
            dar_permiso_al_motor
            ;;
        de-programator)
            aviso "Programator estaba cambiando el motor y se corto a medias. El motor no se toca: lo"
            aviso "termina Programator la proxima vez que arranque. Si no puede, lanza este script con"
            aviso "«--rehacer --sin-modelo»: pone el motor de fabrica y no vuelve a bajar el modelo."
            ;;
    esac
}

# Pone el permiso de ejecucion al motor que esta puesto, solo si le falta: sin el no arranca, y se pierde
# al copiarlo desde otro sistema. El motor puede ser de la persona, asi que no se cambia por otro, y si
# es un enlace, el fichero esta en otro sitio y no se toca.
dar_permiso_al_motor() {
    local motor="$HERRAMIENTAS/llama-server"
    [ ! -x "$motor" ] || return 0
    if [ -L "$motor" ]; then
        aviso "Es un enlace a un fichero que no se puede ejecutar, y sin eso el motor no arranca. No se"
        aviso "toca, porque puede ser de fuera de esta carpeta: ponle tu el permiso con"
        aviso "«chmod +x herramientas/llama-server»."
    elif ! chmod +x "$motor"; then
        aviso "No tiene permiso de ejecucion y no se le ha podido poner. Sin el no arranca: ponselo"
        aviso "tu con «chmod +x herramientas/llama-server»."
    elif [ -x "$motor" ]; then
        aviso "No tenia permiso de ejecucion y se le ha puesto."
    else
        aviso "Tiene permiso de ejecucion, pero este disco no deja ejecutar programas: suele estar"
        aviso "montado con la opcion «noexec». Pon la carpeta de Programator en otro disco."
    fi
}

# Si en la carpeta que se le da se pueden crear enlaces. En un disco exFAT o FAT32, no.
admite_enlaces() {
    local prueba="$1/enlace-de-prueba"
    ln -s destino "$prueba" 2>/dev/null || return 1
    rm -f "$prueba"
}

# Aparta las bibliotecas de llama.cpp sueltas en «herramientas/» que no estan en la carpeta que se le
# da, la del motor nuevo: son de otra compilacion y el motor carga las que encuentra a su lado. Se
# conocen por el nombre. No se borran, porque pudo ponerlas la persona.
apartar_las_de_otra_compilacion() {
    local preparacion="$1" ruta apartado="$HERRAMIENTAS/$CARPETA_DE_LO_APARTADO" numero=1
    local -a sobran=()
    while IFS= read -r -d '' ruta; do
        [ -n "$(find "$preparacion" -name "$(basename "$ruta")" -print -quit)" ] || sobran+=("$ruta")
    done < <(find "$HERRAMIENTAS" -mindepth 1 -maxdepth 1 \( -type f -o -type l \) \
        \( -name 'libggml*.so*' -o -name 'libllama*.so*' -o -name 'libmtmd*.so*' \) -print0)
    [ "${#sobran[@]}" -gt 0 ] || return 0
    while [ -e "$apartado" ]; do
        numero=$((numero + 1))
        apartado="$HERRAMIENTAS/$CARPETA_DE_LO_APARTADO-$numero"
    done
    mkdir "$apartado" || return 1
    for ruta in "${sobran[@]}"; do
        mv -fT -- "$ruta" "$apartado/$(basename "$ruta")" || return 1
    done
    aviso "En «herramientas/» habia bibliotecas de otra compilacion del motor. Se han apartado en"
    aviso "«herramientas/$(basename "$apartado")/». Si no las quieres, borra esa carpeta."
}

# Pone en «herramientas/» el motor de los paquetes ya descargados. Se desempaqueta aparte y se sube
# entero, tambien los enlaces de las bibliotecas. Lo primero que se quita es el «llama-server» que
# hubiera, y es lo ultimo que llega: si se corta por el medio no hay «llama-server», y la vez
# siguiente se pone entero.
poner_el_motor() {
    local preparacion="$HERRAMIENTAS/$CARPETA_DE_LA_PREPARACION" nombre encontrado ruta habia=0
    local ficha="$HERRAMIENTAS/$NOMBRE_DE_LA_FICHA_DEL_MOTOR"
    [ ! -f "$ficha" ] || habia=1
    rm -rf "$preparacion" && mkdir -p "$preparacion" || return 1

    echo "  Descomprimiendo..."
    for nombre in "${PAQUETES_NOMBRE[@]}"; do
        if ! tar -xzf "$DESCARGAS/$nombre" -C "$preparacion"; then
            if admite_enlaces "$preparacion"; then
                alto "no se ha podido descomprimir «descargas/$nombre». Mira si hay sitio en el disco."
            else
                alto "no se ha podido descomprimir «descargas/$nombre»: en este disco no se pueden"
                alto "crear enlaces, y el motor los necesita. Pasa en los discos con formato exFAT o"
                alto "FAT32, como muchos USB: pon la carpeta de Programator en un disco de Linux. Si ya"
                alto "esta en uno, mira si esta lleno."
            fi
            return 1
        fi
    done

    # Cada paquete de Linux trae lo suyo dentro de una subcarpeta con su nombre. Se busca solo en lo
    # recien desempaquetado: en «herramientas/» puede haber otros motores, como el de «motor-anterior/».
    encontrado=$(find "$preparacion" -type f -name llama-server -print -quit)
    if [ -z "$encontrado" ]; then
        alto "los paquetes se han descomprimido pero no aparece «llama-server». Los tienes en"
        alto "«descargas/»: descomprimelos a mano y pon el binario y sus bibliotecas en la raiz de"
        alto "«herramientas/»."
        rm -rf "$preparacion"
        return 1
    fi
    chmod +x "$encontrado" || return 1

    rm -f "$HERRAMIENTAS/llama-server" "$ficha" || return 1
    apartar_las_de_otra_compilacion "$preparacion" || return 1
    # Todo va suelto junto a «llama-server»: es donde busca sus bibliotecas, tambien las de CUDA, que
    # vienen en el otro paquete.
    while IFS= read -r -d '' ruta; do
        mv -fT -- "$ruta" "$HERRAMIENTAS/$(basename "$ruta")" || return 1
    done < <(find "$preparacion" \( -type f -o -type l \) -not -name llama-server -print0)
    printf '# Lo escribe el guion de preparacion al instalar el motor en esta carpeta.\ncompilacion = "%s"\nvariante = "%s"\n' \
        "$VERSION_DEL_MOTOR" "$VARIANTE_DEL_MOTOR" > "$ficha" || return 1
    mv -f "$encontrado" "$HERRAMIENTAS/llama-server" || return 1
    # El motor ya esta puesto: lo que no se pueda borrar aqui no lo estropea.
    rm -rf "$preparacion" || true
    [ "$habia" -eq 0 ] || quitar_lo_que_quedo_abajo
    return 0
}

# Quita las subcarpetas de paquete que dejaba la version anterior de este guion: la de las
# bibliotecas de CUDA, que ya estan arriba, y la del motor si solo tiene enlaces a bibliotecas. Con
# cualquier otra cosa dentro, o con otro nombre, puede ser de la persona y se queda.
quitar_lo_que_quedo_abajo() {
    local carpeta
    while IFS= read -r -d '' carpeta; do
        case "$(basename "$carpeta")" in
            cudart-*) ;;
            llama-*)
                [ -z "$(find "$carpeta" -type f -print -quit)" ] || continue
                [ -n "$(find "$carpeta" -type l -print -quit)" ] || continue
                [ -z "$(find "$carpeta" -type l -not -name '*.so*' -print -quit)" ] || continue
                ;;
            *) continue ;;
        esac
        rm -rf "$carpeta"
    done < <(find "$HERRAMIENTAS" -mindepth 1 -maxdepth 1 -type d -print0)
}

# Si se va a bajar el modelo: no se pide saltarlo y no esta, o se rehace todo.
hay_que_bajar_el_modelo() {
    [ "$SIN_MODELO" -eq 0 ] || return 1
    [ "$REHACER" -eq 1 ] || [ ! -f "$RUTA_MODELO" ]
}

# Los bytes de disco que hacen falta: lo que queda por bajar, lo que ocupa el motor descomprimido si se
# va a poner, y el margen. Cero si no hay que bajar ni poner nada. Lo que dejo una preparacion cortada se
# descuenta, porque se borra al poner el motor.
bytes_que_hacen_falta() {
    local total=0 i
    if hay_que_poner_el_motor; then
        for i in "${!PAQUETES_NOMBRE[@]}"; do
            total=$((total + PAQUETES_BYTES[i] * VECES_EL_PESO_DEL_MOTOR))
            total=$((total + $(lo_que_falta_de "$DESCARGAS/${PAQUETES_NOMBRE[i]}" "${PAQUETES_BYTES[i]}")))
        done
    fi
    if hay_que_bajar_el_modelo; then
        total=$((total + $(lo_que_falta_de "$MODELOS/$MODELO_NOMBRE" "$MODELO_BYTES")))
    fi
    [ "$total" -eq 0 ] || total=$((total + MARGEN_DE_DISCO_GIB * 1073741824))
    if hay_que_poner_el_motor; then
        total=$((total - $(peso_de_la_carpeta "$HERRAMIENTAS/$CARPETA_DE_LA_PREPARACION")))
        [ "$total" -ge 0 ] || total=0
    fi
    echo "$total"
}

# Pregunta a «nvidia-smi» por las tarjetas y su memoria, y termina con una linea que dice con que codigo
# acabo. Si no contesta a tiempo se le mata, siempre que el sistema tenga «timeout».
preguntar_a_nvidia_smi() {
    local -a con_tope=()
    ! command -v timeout >/dev/null 2>&1 || con_tope=(timeout -s KILL "$TOPE_DE_NVIDIA_SMI_S")
    # Una lista vacia, en un bash anterior al 4.4, seria con «set -u» una variable sin definir.
    ${con_tope[@]+"${con_tope[@]}"} nvidia-smi --query-gpu=name,memory.total --format=csv,noheader
    echo "codigo=$?"
}

# Las tarjetas que nombra «nvidia-smi», una por linea con su memoria. Falla si el no responde bien y a
# tiempo o no nombra ninguna: sin tarjeta puede terminar bien y decir «No devices were found». La
# memoria que no sabe la da entre corchetes.
#
# Quien espera es «read», con su propio tope: a un proceso atascado dentro del controlador no lo mata ni
# «timeout», y esperar a que acabe dejaria el guion colgado.
tarjetas_de_nvidia() {
    local dicho=""
    IFS= read -r -d '' -t "$TOPE_DE_NVIDIA_SMI_S" dicho < <(preguntar_a_nvidia_smi 2>/dev/null)
    [[ $dicho == *"codigo=0"$'\n' ]] || return 1
    grep -E ', ([0-9]+ MiB|\[.*\])$' <<< "$dicho"
}

# ---------------------------------------------------------------------------------------------
# COMPROBACIONES ANTES DE EMPEZAR
# ---------------------------------------------------------------------------------------------

titulo "Preparando la carpeta portable de Programator"

AQUI="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$AQUI"
HERRAMIENTAS="$AQUI/herramientas"
DESCARGAS="$AQUI/descargas"
MODELOS="$AQUI/modelos"
RUTA_MODELO="$MODELOS/$MODELO_DESTINO"

if [ ! -f "$AQUI/programator.ejemplo.toml" ]; then
    alto "este script tiene que ejecutarse dentro de la carpeta de Programator, la que trae"
    alto "«programator.ejemplo.toml». Aqui no esta."
    exit 1
fi

if ! leer_compilacion_de_fabrica "$AQUI/$LISTA_DE_COMPILACIONES" "$VARIANTE_DEL_MOTOR"; then
    alto "no se ha podido leer la compilacion del motor de «$LISTA_DE_COMPILACIONES». Tiene que"
    alto "estar junto a este script, nombrar la de fabrica y traer sus paquetes para"
    alto "«$VARIANTE_DEL_MOTOR». Vuelve a descargar el paquete de Programator."
    exit 1
fi
SOBRE_EL_MOTOR=$(decidir_sobre_el_motor)

HACEN_FALTA=$(bytes_que_hacen_falta)
LIBRE_GIB=$(df -BG --output=avail "$AQUI" | tail -1 | tr -dc '0-9')
if [ "$HACEN_FALTA" -eq 0 ]; then
    printf '  Espacio libre aqui:  %s GiB     No hay nada que descargar.\n' "$LIBRE_GIB"
else
    NECESARIO_GIB=$(awk "BEGIN {printf \"%.0f\", $HACEN_FALTA / 1073741824}")
    printf '  Espacio libre aqui:  %s GiB     Hace falta: unos %s GiB\n' "$LIBRE_GIB" "$NECESARIO_GIB"
    if [ "$LIBRE_GIB" -lt "$NECESARIO_GIB" ]; then
        SALIDA="Libera espacio."
        ! hay_que_bajar_el_modelo || SALIDA="Libera espacio o usa «--sin-modelo» si ya tienes uno."
        alto "no hay sitio suficiente. $SALIDA"
        exit 1
    fi
fi

if TARJETAS=$(tarjetas_de_nvidia); then
    bien "Tarjeta NVIDIA detectada. El motor podra usar la GPU."
    nota "$TARJETAS"
elif command -v nvidia-smi >/dev/null 2>&1; then
    aviso "«nvidia-smi» esta, pero falla, no contesta o no nombra ninguna tarjeta: o no hay tarjeta"
    aviso "NVIDIA o su controlador no funciona. Lanzalo tu para ver que dice. La instalacion sigue,"
    aviso "pero mientras siga asi el modelo correra por CPU y sera muy lento."
else
    aviso "No se ha encontrado «nvidia-smi», asi que probablemente no hay tarjeta NVIDIA con sus"
    aviso "controladores instalados. La instalacion sigue, pero el modelo correra por CPU y sera"
    aviso "muy lento. Programator tampoco podra medir la tarjeta, asi que tendras que fijar a mano"
    aviso "«[motor] capas_gpu» en vez de dejarlo en «auto»."
fi

# ---------------------------------------------------------------------------------------------
# EL MOTOR
# ---------------------------------------------------------------------------------------------

titulo "1 de 3. El motor de inferencia ($VERSION_DEL_MOTOR)"

mkdir -p "$HERRAMIENTAS" "$DESCARGAS"

atender_el_motor_que_hay
if hay_que_poner_el_motor; then
    for i in "${!PAQUETES_NOMBRE[@]}"; do
        asegurar_pieza "${PAQUETES_NOMBRE[i]}" \
            "$PUBLICACIONES_DE_LLAMA/$VERSION_DEL_MOTOR/${PAQUETES_NOMBRE[i]}" \
            "${PAQUETES_SHA[i]}" "${PAQUETES_BYTES[i]}" "$DESCARGAS" || exit 1
    done
    if ! poner_el_motor; then
        alto "el motor no ha quedado puesto. Vuelve a lanzar el script con las mismas opciones."
        if hay_que_bajar_el_modelo && [ -f "$RUTA_MODELO" ]; then
            alto "Anade «--sin-modelo» para no volver a bajar el modelo, que ya lo tienes."
        fi
        exit 1
    fi
    bien "Motor colocado en «herramientas/»."
    dar_permiso_al_motor
fi

# ---------------------------------------------------------------------------------------------
# EL MODELO
# ---------------------------------------------------------------------------------------------

titulo "2 de 3. El modelo"

mkdir -p "$MODELOS"

if [ "$SIN_MODELO" -eq 1 ]; then
    aviso "Saltado por «--sin-modelo». Acuerdate de apuntar «[motor] modelo» de tu"
    aviso "«programator.toml» al fichero GGUF que quieras usar."
elif ! hay_que_bajar_el_modelo; then
    bien "«modelos/$MODELO_DESTINO» ya esta. Se salta."
else
    asegurar_pieza "$MODELO_NOMBRE" "$MODELO_URL" "$MODELO_SHA" "$MODELO_BYTES" "$MODELOS" || exit 1
    mv -f "$MODELOS/$MODELO_NOMBRE" "$RUTA_MODELO"
    bien "Modelo colocado como «modelos/$MODELO_DESTINO»."
fi

# ---------------------------------------------------------------------------------------------
# LA CONFIGURACION, Y LA COMPROBACION FINAL
# ---------------------------------------------------------------------------------------------

titulo "3 de 3. La configuracion"

TOML="$AQUI/programator.toml"
if [ -f "$TOML" ]; then
    bien "«programator.toml» ya existe. No se toca: es tuyo."
else
    cp "$AQUI/programator.ejemplo.toml" "$TOML"
    bien "Creado «programator.toml» a partir del ejemplo."
fi

titulo "Comprobacion"

if [ -x "$AQUI/programator" ]; then
    echo
    "$AQUI/programator" --diagnostico
    echo
    bien "Si el «Encaje» de arriba dice cuantas capas caben en tu tarjeta, esta listo."
    nota "Arranca con «./programator» y te pedira la carpeta del proyecto."
elif [ -f "$AQUI/programator" ]; then
    aviso "«programator» esta en esta carpeta, pero no se puede ejecutar. Ponle el permiso con"
    aviso "«chmod +x programator». Si ya lo tiene, es que este disco no deja ejecutar programas, como"
    aviso "los montados con la opcion «noexec»: pon la carpeta de Programator en otro disco."
else
    aviso "No se ha encontrado el ejecutable «programator» en esta carpeta."
    aviso "Compilalo con «cargo build --release» y copia «target/release/programator» aqui."
fi

echo
nota "La carpeta «descargas/» guarda los paquetes comprimidos del motor. Puedes borrarla:"
nota "solo sirve para no tener que volver a bajarlos si algun dia rehaces la instalacion."
echo
