"""La comprobación diaria del motor: prueba Programator contra la compilación de llama.cpp de la
última versión estable y lo cuenta en GitHub.

La lanza el flujo `.github/workflows/motor-diario.yml`, en tres órdenes, una por trabajo:

    consultar   ¿Hay una estable nueva que comprobar? Escribe la respuesta para el flujo.
    comprobar   En un sistema: baja el motor de CPU y el modelo pequeño, comprueba su huella antes
                de usarlos, compila Programator y lanza `--comprobar-motor`. Si pasa, parte
                el modelo en varios ficheros con el `llama-gguf-split` del mismo paquete y lo lanza
                otra vez con la primera parte. En Linux saca además las listas de las fuentes, las
                revisa (ninguna vacía y, frente a la última entrada, no faltan más nombres de los
                que admite el umbral) y compone la entrada nueva de la lista de compatibles.
    informar    Con los resultados de los dos sistemas, abre o pone al día una sola petición de
                cambio (si todo pasa) o un solo aviso (si algo falla).

Solo usa la biblioteca estándar de Python y, para escribir en GitHub, la orden `gh` de los
ejecutores. No ejecuta nada bajado sin comprobar antes su huella contra la que publica su origen.
"""

import argparse
import errno
import hashlib
import http.client
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import tomllib
import urllib.error
import urllib.request
import zipfile
from pathlib import Path
from typing import NamedTuple

# ------------------------------------------------------------------------------------------------
# Lo que se puede cambiar, con su origen
# ------------------------------------------------------------------------------------------------

# El repositorio de llama.cpp y la API de GitHub con que se pregunta por sus publicaciones
# (https://docs.github.com/en/rest/releases/releases#get-the-latest-release).
REPOSITORIO_DE_LLAMA = "ggml-org/llama.cpp"
API_DE_GITHUB = "https://api.github.com"
# La versión de la API que se pide, la que documenta GitHub
# (https://docs.github.com/en/rest/about-the-rest-api/api-versions).
VERSION_DE_LA_API = "2022-11-28"

# Cada estable de llama.cpp (v1.x) publica solo este fichero, que nombra la compilación bNNNNN
# cuyos paquetes usa (v1.1.1 publica «b12977»; v1.2.0, «b13368»).
FICHERO_DE_LA_COMPILACION = "nightly-tag.txt"
# Lo más que puede ocupar ese fichero: «b13368» y el salto de línea son 7 bytes.
BYTES_MAXIMOS_DEL_FICHERO_DE_LA_COMPILACION = 64
# Cómo nombra llama.cpp sus compilaciones (https://github.com/ggml-org/llama.cpp/releases).
FORMA_DE_LA_COMPILACION = re.compile(r"b[0-9]+")

# El paquete de CPU de cada sistema: los ejecutores de GitHub no tienen tarjeta gráfica. Nombres de
# las publicaciones b12977 y b13368 (https://github.com/ggml-org/llama.cpp/releases/tag/b13368).
PAQUETES_DE_CPU = {
    "linux": "llama-{compilacion}-bin-ubuntu-x64.tar.gz",
    "windows": "llama-{compilacion}-bin-win-cpu-x64.zip",
}
# El motor dentro de cada paquete.
BINARIO_DEL_MOTOR = {"linux": "llama-server", "windows": "llama-server.exe"}
# El programa que parte un modelo en varios ficheros, dentro del mismo paquete
# (https://github.com/ggml-org/llama.cpp/tree/b13368/tools/gguf-split).
BINARIO_DE_PARTIR = {"linux": "llama-gguf-split", "windows": "llama-gguf-split.exe"}
# Programator compilado con «cargo build --release», desde la raíz del repositorio.
PROGRAMATOR_COMPILADO = {
    "linux": "target/release/programator",
    "windows": "target/release/programator.exe",
}
SISTEMAS = ("linux", "windows")

# Los paquetes de la entrada de «motor/compatibles.toml»: los de las variantes que instalan los
# guiones de preparación (preparar-portable.ps1 y preparar-portable.sh), con las mismas formas de
# nombre que la entrada de fábrica. La biblioteca de CUDA de Windows no lleva compilación en el
# nombre.
PAQUETES_DE_LA_ENTRADA = [
    ("windows-cuda-12.4-x64", "llama-{compilacion}-bin-win-cuda-12.4-x64.zip"),
    ("windows-cuda-12.4-x64", "cudart-llama-bin-win-cuda-12.4-x64.zip"),
    ("linux-cuda-12.8-x64", "llama-{compilacion}-bin-ubuntu-cuda-12.8-x64.tar.gz"),
    ("linux-cuda-12.8-x64", "cudart-llama-{compilacion}-bin-ubuntu-cuda-12.8-x64.tar.gz"),
]

# El modelo pequeño de la comprobación, fijado a una revisión para que no cambie por debajo. Los
# cuatro datos salen de la API de Hugging Face
# (https://huggingface.co/api/models/ggml-org/Qwen3-0.6B-GGUF?blobs=true: «sha» del repositorio,
# y «size» y «lfs.sha256» del fichero). Es un Qwen3 de 0,6B en Q8_0, cuya plantilla de chat admite
# herramientas, y cabe en los 16 GB de un ejecutor.
MODELO_REPOSITORIO = "ggml-org/Qwen3-0.6B-GGUF"
MODELO_FICHERO = "Qwen3-0.6B-Q8_0.gguf"
MODELO_REVISION = "afe8ad3577aa22500b3cd1c880f153b3b0e1cae8"
MODELO_SHA256 = "361cc68159042c36ebff7715dc5a2e4612153e88f3e9c9c234820849d6dc9e1d"
MODELO_BYTES = 804753632
# Dirección de un fichero de una revisión fija (https://huggingface.co/docs/hub/en/api).
DESCARGA_DE_HUGGING_FACE = "https://huggingface.co/{repositorio}/resolve/{revision}/{fichero}"

# Cuántos tensores lleva como mucho cada parte del modelo partido (`--split-max-tensors`). El modelo
# de arriba tiene 311: con 160 sale en dos partes, las justas para probar uno partido.
TENSORES_MAXIMOS_POR_PARTE = 160
# Dónde se dejan las partes, dentro de la carpeta de trabajo, y cómo empieza su nombre. Ocupan lo
# mismo que el modelo y se borran al terminar de usarlas.
CARPETA_DE_LAS_PARTES = "partido"
PREFIJO_DE_LAS_PARTES = "modelo"
# El final del nombre de cada parte, con su número y cuántas son
# (`llama_split_path`, https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama.cpp#L545).
FORMA_DE_UNA_PARTE = re.compile(r".*-([0-9]{5})-of-([0-9]{5})\.gguf")

# Las fuentes de llama.cpp de donde salen las listas: las que lee «--listas-del-motor» dentro de
# su carpeta, bajadas de la etiqueta de la compilación.
FUENTES_DE_LAS_LISTAS = ("src/llama-arch.cpp", "src/llama-vocab.cpp")
FUENTES_EN_GITHUB = "https://raw.githubusercontent.com/{repositorio}/{compilacion}/{fuente}"

# La lista de compilaciones comprobadas, desde la raíz del repositorio.
LISTA_DE_COMPATIBLES = "motor/compatibles.toml"
CARGO_TOML = "Cargo.toml"

# Los títulos y la rama: con ellos se busca lo abierto, para no abrir nunca dos veces lo mismo.
TITULO_DEL_AVISO = "llama.cpp {compilacion} rompe Programator"
# El aviso de cuando los dos sistemas pasan pero no llegó la lista nueva (el artefacto de Linux):
# la compilación no rompe nada, así que no lleva el título de arriba ni impide volver a probarla.
TITULO_DEL_AVISO_SIN_LA_LISTA = "llama.cpp {compilacion} pasa, pero no llegó la lista nueva"
# El aviso de cuando la comprobación no pudo terminar por algo ajeno al motor (la red, GitHub, Hugging
# Face, el disco, la compilación de Programator o partir el modelo): no se sabe si la compilación
# rompe algo. Tampoco impide volver a probarla.
TITULO_DEL_AVISO_SIN_COMPROBAR = "llama.cpp {compilacion} sin comprobar"
# El aviso de cuando una descarga completa no es lo que publica su origen. Alguien tiene que mirarlo:
# mientras siga abierto no se vuelve a probar la compilación.
TITULO_DEL_AVISO_DE_LA_DESCARGA = "llama.cpp {compilacion}: una descarga no es la publicada"
# Los avisos que impiden volver a probar su compilación, salvo a mano, y los que dejan de hacer falta
# en cuanto una comprobación posterior abre otra cosa.
TITULOS_QUE_ESPERAN_A_UNA_PERSONA = (TITULO_DEL_AVISO, TITULO_DEL_AVISO_DE_LA_DESCARGA)
TITULOS_PASAJEROS = (TITULO_DEL_AVISO_SIN_LA_LISTA, TITULO_DEL_AVISO_SIN_COMPROBAR)
# Cómo se lee en el título de un aviso pasajero la compilación que nombra.
FORMA_DE_UN_TITULO_PASAJERO = re.compile("|".join(
    re.escape(titulo).replace(re.escape("{compilacion}"), "(b[0-9]+)") for titulo in TITULOS_PASAJEROS))
TITULO_DE_LA_PETICION = "llama.cpp {compilacion} comprobado"
RAMA_DE_LA_PETICION = "motor-diario/{compilacion}"
# Cuántos abiertos se miran al buscar: de sobra para un repositorio con pocos avisos.
ABIERTOS_QUE_SE_MIRAN = 200

# El autor de los commits del flujo: el usuario del GITHUB_TOKEN, como documenta actions/checkout
# (https://github.com/actions/checkout#push-a-commit-using-the-built-in-token).
AUTOR_DEL_COMMIT = "github-actions[bot]"
CORREO_DEL_AUTOR = "41898282+github-actions[bot]@users.noreply.github.com"
# Cómo nombra `gh` a ese mismo usuario como autor de un aviso o de una petición: a las aplicaciones
# les pone «app/» delante (`MarshalJSON` de `Author`,
# https://github.com/cli/cli/blob/trunk/api/queries_issue.go). Solo cuentan, se cambian y se cierran
# los suyos: los de una persona, ni se miran.
AUTOR_DE_LOS_AVISOS = "app/github-actions"

# Cómo se presenta este guion a los servidores.
AGENTE_HTTP = "programator-motor-diario"

# Tiempos máximos, en segundos: de cada petición de red, de la compilación de Programator y de la
# comprobación del motor. Una comprobación con un modelo de 0,6B en CPU tarda minutos; el tope
# evita que un motor colgado agote las seis horas de un ejecutor.
TIEMPO_DE_ESPERA_DE_LA_RED = 120
TIEMPO_MAXIMO_DE_LA_COMPILACION = 3600
TIEMPO_MAXIMO_DE_LA_COMPROBACION = 1800
# Partir el modelo es leer y escribir 805 MB en el disco. Fijado sin medir en un ejecutor, holgado
# hasta para un disco de unos pocos MB por segundo.
TIEMPO_MAXIMO_DE_PARTIR = 600
# «programator --listas-del-motor» solo lee dos fuentes ya bajadas, sin red: el tope únicamente
# evita esperar a un Programator colgado. Fijado sin medir, holgado frente a una lectura local.
TIEMPO_MAXIMO_DE_LAS_LISTAS = 120
# Cada orden de `gh` o de `git` (consultas a GitHub, el commit y el empujón de la rama): una sola
# operación de red pequeña. Fijado sin medir, como el de cada petición de red.
TIEMPO_MAXIMO_DE_GH_Y_GIT = 120

# En Linux, donde corre la CI, cada orden va en su propia sesión, y con ella en su propio grupo de
# procesos, que heredan sus descendientes (`start_new_session`,
# https://docs.python.org/3/library/subprocess.html#subprocess.Popen; setsid(2),
# https://man7.org/linux/man-pages/man2/setsid.2.html). Así, al vencer su tiempo se puede matar a
# todo lo que lanzó, no solo a ella: `subprocess.run` mata solo al hijo, y `cargo` dejaba vivos a
# sus compiladores y a sus pruebas. En Windows no hay grupos así y se mata solo a la orden: lo
# que ella lanzara sigue vivo hasta terminar; para matarlo haría falta un Job Object.
EN_SU_PROPIA_SESION = os.name == "posix"
# Las variables con claves que el flujo pone en el entorno (`GITHUB_TOKEN` para la API y `GH_TOKEN`
# para `gh`): no llegan a lo que se compila o se baja (`cargo`, Programator y el `llama-server` que
# este lanza), que no las necesita.
VARIABLES_CON_CLAVES = ("GITHUB_TOKEN", "GH_TOKEN")
# Las descargas se leen y se resumen en trozos de 1 MiB.
BLOQUE_DE_DESCARGA = 1024 * 1024

# Lo que se copia de la salida de cada sistema en el aviso o la petición: el final, que es donde
# está la tabla o el error.
LINEAS_MAXIMAS_DE_LA_SALIDA = 60
SIN_RESULTADO = "sin resultado: el trabajo de este sistema no llegó a terminar"

# Las etapas de un sistema, en orden. «hecho» es que pasaron todas.
ETAPA_PREPARAR = "preparar"
ETAPA_COMPILAR = "compilar"
ETAPA_COMPROBAR = "comprobar"
ETAPA_PARTIR = "partir"
ETAPA_COMPROBAR_PARTIDO = "comprobar partido"
ETAPA_LISTAS = "listas"
ETAPA_HECHO = "hecho"

# El encabezado de la tabla de cada comprobación en la salida de un sistema.
MODELO_ENTERO = "Modelo en un fichero"
MODELO_PARTIDO = "Modelo partido en varios ficheros"

# De qué es el fallo que paró a un sistema, en la clave `CLAVE_DEL_FALLO` de su resultado.
CLAVE_DEL_FALLO = "fallo"
FALLO_DEL_MOTOR = "motor"
FALLO_AJENO = "ajeno"
FALLO_DE_LA_DESCARGA = "descarga"
# Las etapas en que ningún fallo dice nada del motor: aún no se ha usado, o lo que falla es partir.
ETAPAS_AJENAS_AL_MOTOR = (ETAPA_COMPILAR, ETAPA_PARTIR)
# Lo que escribe «cargo test» cuando compiló las pruebas y alguna falló; sin ello, no llegó a
# lanzarlas (la red, el disco, la compilación).
SENAL_DE_PRUEBAS_EN_ROJO = "error: test failed"
# Los colores y los enlaces que una orden mete en su salida, aunque no escriba en un terminal: el
# flujo pone CARGO_TERM_COLOR=always. Son las secuencias CSI y OSC de ECMA-48
# (https://ecma-international.org/publications-and-standards/standards/ecma-48/).
SECUENCIAS_DE_TERMINAL = re.compile(
    r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")

# Las dos listas que escribe «programator --listas-del-motor», con las claves de cada entrada de la
# lista de compatibles.
CLAVES_DE_LAS_LISTAS = ("arquitecturas", "pre_tokenizadores")
# Cuántos nombres de la última entrada pueden faltar en una lista antes de dar la extracción por
# rota y abrir el aviso en vez de la petición: más del 10 % de cualquiera de las dos listas.
# Se fijó en la 1.7.0 (16/12/2026), sin medirlo. Por debajo, llama.cpp puede haber retirado nombres
# de verdad: la petición se abre y los nombra.
PORCENTAJE_MAXIMO_DE_NOMBRES_QUE_FALTAN = 10
# Dónde guarda el resultado de un sistema los nombres que faltan, y el título del apartado que los
# cuenta en la petición.
CLAVE_DE_LOS_QUE_FALTAN = "nombres_que_ya_no_estan"
APARTADO_DE_LOS_QUE_FALTAN = "Nombres que ya no están"

ALGORITMO_DE_LA_HUELLA = "sha256:"
LARGO_DE_LA_HUELLA = 64
FORMA_DE_LA_FECHA = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")

# Lo que dice la salida «estable» del flujo cuando la compilación se pide a mano: no hay estable
# detrás, y el aviso y la petición lo cuentan como «la compilación de la estable pedida a mano».
ESTABLE_PEDIDA_A_MANO = "pedida a mano"


class FalloDelMotorDiario(Exception):
    """Algo que impide seguir, dicho para quien lea el registro del flujo o el aviso."""


class FalloAjeno(FalloDelMotorDiario):
    """Un fallo que no dice nada del motor: una descarga cortada, una publicación a medio subir, una
    orden que no termina. Mañana puede no estar."""


class DescargaAlterada(FalloDelMotorDiario):
    """Una descarga completa que no es la que publica su origen."""


# Los fallos que paran una orden y se cuentan en una línea, sin traza: los propios y los que traen
# la red (URLError es un OSError), una orden que no está (`gh` sin instalar: FileNotFoundError),
# una respuesta de la API sin la clave esperada (KeyError) o con otro tipo de dato (TypeError,
# ValueError, que incluye los fallos de JSON y de TOML). Una respuesta cortada a medias es una
# HTTPException que no es OSError (IncompleteRead,
# https://docs.python.org/3/library/http.client.html#http.client.IncompleteRead). MemoryError es
# quedarse sin memoria.
FALLOS_QUE_SE_CUENTAN = (FalloDelMotorDiario, OSError, http.client.HTTPException, KeyError,
                         ValueError, TypeError, MemoryError)

# Los errores del sistema al descomprimir: sin espacio, sin cuota o con el fichero demasiado grande;
# sin permiso o en un disco de solo lectura; un disco que falla; demasiados ficheros abiertos, y sin
# memoria (https://docs.python.org/3/library/errno.html). Cualquier otro es del comprimido, y salen de
# muchas clases: con unos bytes de menos, `zipfile` pide al sistema una posición que no existe y es
# un OSError con EINVAL.
ERRORES_DEL_SISTEMA = frozenset({
    errno.ENOSPC, errno.EDQUOT, errno.EFBIG, errno.EACCES, errno.EPERM, errno.EROFS, errno.EIO,
    errno.EMFILE, errno.ENFILE, errno.ENOMEM})

# El código HTTP de una dirección que no existe.
HTTP_NO_ESTA = 404

# Lo que se abre en GitHub al informar.
ABRIR_LA_PETICION = "petición"
ABRIR_EL_AVISO = "aviso"
ABRIR_EL_AVISO_SIN_LA_LISTA = "aviso sin la lista"
ABRIR_EL_AVISO_SIN_COMPROBAR = "aviso sin comprobar"
ABRIR_EL_AVISO_DE_LA_DESCARGA = "aviso de la descarga"
# Con cuáles de ellos la comprobación ha llegado a un resultado: se sabe si la compilación pasa.
ABRIR_CON_RESULTADO = (ABRIR_LA_PETICION, ABRIR_EL_AVISO, ABRIR_EL_AVISO_SIN_LA_LISTA)


class Paquete(NamedTuple):
    """Un fichero publicado, con lo que se espera de él al bajarlo."""

    nombre: str
    direccion: str
    sha256: str
    bytes: int


# ------------------------------------------------------------------------------------------------
# Textos para personas: cada uno se compone aquí, en una función con nombre, y no donde se lanza
# o se imprime. Los lee quien mire el registro del flujo, el aviso, la petición o el commit.
# ------------------------------------------------------------------------------------------------


def texto_compilacion_mal_nombrada(compilacion):
    """El fallo de un `nightly-tag.txt` (o de una compilación pedida) que no es bNNNNN."""
    return f"«{FICHERO_DE_LA_COMPILACION}» no nombra una compilación bNNNNN: «{compilacion}»"


def texto_paquete_sin_huella(digest):
    """El fallo de un paquete cuyo `digest` no empieza por `sha256:`."""
    return f"el paquete no publica una huella SHA-256: «{digest}»"


def texto_huella_que_no_es_sha256(digest):
    """El fallo de un `digest` que no trae 64 cifras hexadecimales."""
    return f"la huella publicada no es SHA-256: «{digest}»"


def texto_publicacion_sin_el_paquete(nombre):
    """El fallo de una publicación que no trae el fichero `nombre`."""
    return f"la publicación no trae «{nombre}»"


def texto_peso_distinto(paquete, bytes_bajados):
    """El fallo de una descarga que no pesa lo que publica su origen."""
    return f"«{paquete.nombre}» pesa {bytes_bajados} bytes y se esperaban {paquete.bytes}"


def texto_huella_distinta(paquete, huella):
    """El fallo de una descarga cuya huella no es la que publica su origen."""
    return f"la huella de «{paquete.nombre}» es {huella} y se esperaba {paquete.sha256}"


def texto_pedida_a_mano(compilacion):
    """Por qué se comprueba: la compilación se pidió a mano."""
    return f"{compilacion} pedida a mano"


def texto_ya_en_la_lista(compilacion):
    """Por qué no se comprueba: la compilación ya está en la lista de compatibles."""
    return f"{compilacion} ya está en {LISTA_DE_COMPATIBLES}"


def texto_con_el_aviso_abierto(compilacion):
    """Por qué no se comprueba: la compilación ya tiene su aviso abierto."""
    return f"{compilacion} ya tiene su aviso abierto"


def texto_compilacion_nueva(compilacion):
    """Por qué se comprueba: la compilación es nueva."""
    return f"{compilacion} es nueva"


def texto_publicacion_sin_fecha(fecha):
    """El fallo de una publicación sin fecha AAAA-MM-DD; `fecha` es lo que se leyó."""
    return f"la publicación no trae fecha: «{fecha}»"


def texto_listas_que_no_son_toml(fallo):
    """El fallo de una salida de `--listas-del-motor` que `tomllib` no lee."""
    return f"lo que escribe --listas-del-motor no es TOML: {fallo}"


def texto_lista_vacia(clave):
    """El fallo de una lista de las fuentes que falta o está vacía."""
    return f"la lista «{clave}» que sale de las fuentes falta o está vacía: la extracción está rota"


def texto_faltan_demasiados(clave, que_faltan, cuantos_habia, anterior):
    """El fallo de una lista a la que le faltan más nombres de la entrada `anterior` de los que
    admite el umbral; `cuantos_habia` es el número de nombres de esa lista en la entrada."""
    return (
        f"faltan {len(que_faltan)} de los {cuantos_habia} nombres de «{clave}» de "
        f"{anterior} (más del {PORCENTAJE_MAXIMO_DE_NOMBRES_QUE_FALTAN} %): la "
        f"extracción se da por rota. Faltan: {', '.join(que_faltan)}"
    )


def texto_fichero_demasiado_grande(direccion, bytes_maximos):
    """El fallo de un fichero que ocupa más de lo que se admite."""
    return f"«{direccion}» ocupa más de {bytes_maximos} bytes"


def texto_ruta_que_sale_de_su_carpeta(archivo, nombre):
    """El fallo de un comprimido `archivo` con una entrada `nombre` que saldría de su carpeta."""
    return f"«{archivo}» trae una ruta que sale de su carpeta: «{nombre}»"


def texto_no_se_descomprime(archivo, fallo):
    """El fallo de un comprimido `archivo` que es el publicado y no se puede descomprimir."""
    return (f"«{archivo}» ha llegado entero y con la huella publicada, pero no se puede "
            f"descomprimir: {type(fallo).__name__}: {fallo}")


def texto_direccion_que_no_esta(direccion):
    """El fallo de una dirección que no existe, para que no parezca un corte de red."""
    return (f"no existe «{direccion}» (404). No es un corte de red: o aún no está publicado, o ha "
            f"cambiado de sitio. Si sigue faltando, hay que corregir la dirección, que sale de lo "
            f"que hay al principio de {Path(__file__).name}")


def texto_paquete_sin_el_binario(nombre):
    """El fallo de un paquete descomprimido que no trae el binario `nombre`."""
    return f"el paquete no trae «{nombre}»"


def texto_aviso_superado(ejecucion):
    """Lo que se escribe al cerrar un aviso pasajero que ya no hace falta."""
    return f"La comprobación ha vuelto a correr y este aviso ya no hace falta. Ejecución: {ejecucion}"


def texto_aviso_sustituido(compilacion, ejecucion):
    """Lo que se escribe al cerrar un aviso pasajero de una compilación anterior."""
    return f"Lo sustituye {compilacion}, más nueva y ya comprobada. Ejecución: {ejecucion}"


def texto_no_se_parte(codigo, salida):
    """El fallo de `llama-gguf-split`, con su código y lo que escribió."""
    return f"llama-gguf-split no pudo partir el modelo (código {codigo}): {salida}"


def texto_partes_que_no_casan(nombres):
    """El fallo de unas partes que no son las de un modelo entero; `nombres` son las que hay."""
    return ("llama-gguf-split no dejó un modelo entero en varias partes: "
            f"{', '.join(nombres) or 'ningún fichero'}")


def texto_tabla_de(modelo, salida):
    """La salida de una comprobación, encabezada por el modelo con que se hizo."""
    return f"{modelo}:\n{salida.strip()}"


def texto_falla_solo_el_partido(compilacion, sistemas):
    """Que en `sistemas` el modelo pasa en un fichero y no pasa partido."""
    return (
        f"**Falla solo el modelo partido** ({', '.join(sistemas)}): con el modelo en un fichero la "
        f"comprobación pasa, y con el mismo modelo partido en varios por llama-gguf-split no. Lo "
        f"que hay que mirar es cómo carga {compilacion} los modelos partidos."
    )


def texto_orden_sin_terminar(programa, tiempo_maximo):
    """El fallo de una orden que no terminó en su tiempo máximo, en segundos."""
    return f"«{programa}» no terminó en {tiempo_maximo} s"


def texto_fallo_de_gh(argumentos, salida):
    """El fallo de una orden `gh`, con sus dos primeros argumentos y lo que escribió."""
    return f"gh {argumentos[0]} {argumentos[1]} falló: {salida}"


def texto_fallo_de_git(argumentos, salida):
    """El fallo de una orden `git`, con su primer argumento y lo que escribió."""
    return f"git {argumentos[0]} falló: {salida}"


def texto_salida_con_el_fallo(salida, fallo):
    """La salida de un sistema con el fallo que lo paró añadido al final, con el tipo del fallo."""
    return f"{salida}\n{type(fallo).__name__}: {fallo}".strip()


def texto_etapa_y_codigo(etapa, codigo):
    """La última línea del registro de un sistema: dónde se quedó y con qué código salió."""
    return f"etapa: {etapa}, código: {codigo}"


def texto_fallo_en_el_registro(fallo):
    """Lo que escribe el guion en la salida de error cuando uno de sus fallos lo para."""
    return f"motor-diario: {fallo}"


def texto_fallo_ajeno_en_el_registro(fallo):
    """Lo que escribe el guion en la salida de error cuando lo para un fallo que no es suyo (la red,
    una orden que no está, una respuesta sin lo esperado), con su tipo, que dice de dónde viene."""
    return f"motor-diario: {type(fallo).__name__}: {fallo}"


def linea_de_salida_del_flujo(clave, valor):
    """Una salida del paso, con la forma `clave=valor` de GITHUB_OUTPUT, sin salto de línea."""
    return f"{clave}={valor}"


def mensaje_del_commit(titulo):
    """El mensaje del commit que añade la entrada nueva a la lista de compatibles."""
    return f"motor: {titulo}"


def direccion_de_la_ejecucion(entorno):
    """La dirección de la ejecución del flujo, con las variables de GitHub Actions de `entorno`;
    la que falte queda vacía."""
    return (f"{entorno.get('GITHUB_SERVER_URL', '')}/{entorno.get('GITHUB_REPOSITORY', '')}"
            f"/actions/runs/{entorno.get('GITHUB_RUN_ID', '')}")


# ------------------------------------------------------------------------------------------------
# Lógica que decide (pura)
# ------------------------------------------------------------------------------------------------


def compilacion_de_la_estable(texto):
    """La compilación bNNNNN que nombra el `nightly-tag.txt` de una estable."""
    compilacion = texto.strip()
    if not FORMA_DE_LA_COMPILACION.fullmatch(compilacion):
        raise FalloDelMotorDiario(texto_compilacion_mal_nombrada(compilacion))
    return compilacion


def huella_del_digest(digest):
    """La huella SHA-256 en minúscula de un `assets[].digest` de la API de GitHub. Con otra forma no
    hay con qué comparar la descarga, y eso no dice nada del motor."""
    if not isinstance(digest, str) or not digest.startswith(ALGORITMO_DE_LA_HUELLA):
        raise FalloAjeno(texto_paquete_sin_huella(digest))
    huella = digest[len(ALGORITMO_DE_LA_HUELLA):].lower()
    if len(huella) != LARGO_DE_LA_HUELLA or not all(c in "0123456789abcdef" for c in huella):
        raise FalloAjeno(texto_huella_que_no_es_sha256(digest))
    return huella


def paquete_de(publicacion, nombre):
    """El paquete `nombre` de una publicación de la API de GitHub, con su huella."""
    for fichero in publicacion.get("assets", []):
        if fichero.get("name") == nombre:
            return Paquete(
                nombre,
                fichero["browser_download_url"],
                huella_del_digest(fichero.get("digest")),
                int(fichero["size"]),
            )
    raise FalloAjeno(texto_publicacion_sin_el_paquete(nombre))


def es_del_sistema(fallo):
    """Si lo que paró la descompresión es del sistema y no del comprimido."""
    return isinstance(fallo, MemoryError) or (
        isinstance(fallo, OSError) and fallo.errno in ERRORES_DEL_SISTEMA)


def nombre_del_paquete(plantilla, compilacion):
    """El nombre de un paquete de `compilacion` según su plantilla."""
    return plantilla.format(compilacion=compilacion)


def comprobar_descarga(paquete, huella, bytes_bajados):
    """Falla si lo bajado no es lo publicado: ni se descomprime ni se ejecuta. Si faltan bytes, la
    descarga se cortó; si están todos o sobran, no es el mismo fichero."""
    if bytes_bajados < paquete.bytes:
        raise FalloAjeno(texto_peso_distinto(paquete, bytes_bajados))
    if bytes_bajados > paquete.bytes:
        raise DescargaAlterada(texto_peso_distinto(paquete, bytes_bajados))
    if huella != paquete.sha256:
        raise DescargaAlterada(texto_huella_distinta(paquete, huella))


def versiones_de_la_lista(texto):
    """Las compilaciones que ya están en la lista de compatibles."""
    return {entrada["version"] for entrada in tomllib.loads(texto).get("compilacion", [])}


def hay_que_comprobar(compilacion, versiones, titulos_abiertos, a_mano):
    """Si hay que comprobar `compilacion`, y por qué.

    Una compilación que ya está en la lista no se comprueba nunca, tampoco pedida a mano: su entrada
    saldría repetida, Programator rechazaría la lista y se abriría un aviso falso de rotura. A mano
    se comprueba aunque tenga su aviso abierto.
    """
    if compilacion in versiones:
        return False, texto_ya_en_la_lista(compilacion)
    if a_mano:
        return True, texto_pedida_a_mano(compilacion)
    if any(titulo.format(compilacion=compilacion) in titulos_abiertos
           for titulo in TITULOS_QUE_ESPERAN_A_UNA_PERSONA):
        return False, texto_con_el_aviso_abierto(compilacion)
    return True, texto_compilacion_nueva(compilacion)


def numero_del_abierto(abiertos, titulo):
    """El número del aviso o la petición abierta con ese título exacto, o None."""
    for abierto in abiertos:
        if abierto.get("title") == titulo:
            return abierto.get("number")
    return None


def solo_los_del_flujo(abiertos):
    """De unos avisos o peticiones, los que abrió el flujo. El autor falta si se borró su cuenta."""
    return [abierto for abierto in abiertos
            if (abierto.get("author") or {}).get("login") == AUTOR_DE_LOS_AVISOS]


def avisos_que_cerrar(abiertos, compilacion, que, ejecucion):
    """Los avisos abiertos que dejan de hacer falta al abrir `que` para `compilacion`: el número de
    cada uno y lo que se escribe al cerrarlo. Son los pasajeros de esa compilación, menos el que se
    acaba de abrir, y, si se ha llegado a un resultado, los de las anteriores. Solo los que abrió el
    flujo."""
    abierto_ahora = AVISOS[que][0] if que in AVISOS else None
    superados = {pasajero.format(compilacion=compilacion)
                 for pasajero in TITULOS_PASAJEROS if pasajero != abierto_ahora}
    cerrar = []
    for aviso in solo_los_del_flujo(abiertos):
        pasajero = FORMA_DE_UN_TITULO_PASAJERO.fullmatch(aviso["title"])
        if aviso["title"] in superados:
            cerrar.append((aviso["number"], texto_aviso_superado(ejecucion)))
        elif (que in ABRIR_CON_RESULTADO and pasajero
              and _numero_de(pasajero[pasajero.lastindex]) < _numero_de(compilacion)):
            cerrar.append((aviso["number"], texto_aviso_sustituido(compilacion, ejecucion)))
    return cerrar


def primera_parte(nombres):
    """De los ficheros que dejó `llama-gguf-split`, el de la primera parte. Falla si no son todas
    las de un modelo partido, o si es una sola: con ella no se probaría nada nuevo."""
    por_numero = {}
    for nombre in nombres:
        forma = FORMA_DE_UNA_PARTE.fullmatch(nombre)
        if forma:
            por_numero[int(forma[1]), int(forma[2])] = nombre
    cuantas = len(nombres)
    if cuantas < 2 or set(por_numero) != {(n, cuantas) for n in range(1, cuantas + 1)}:
        raise FalloDelMotorDiario(texto_partes_que_no_casan(sorted(nombres)))
    return por_numero[1, cuantas]


def version_de_programator(cargo_toml):
    """La versión de Programator que se compila, de su `Cargo.toml`."""
    return tomllib.loads(cargo_toml)["package"]["version"]


def fecha_de_publicacion(publicacion):
    """El día (AAAA-MM-DD, UTC) en que se publicó la compilación."""
    fecha = str(publicacion.get("published_at", ""))[:10]
    if not FORMA_DE_LA_FECHA.fullmatch(fecha):
        raise FalloDelMotorDiario(texto_publicacion_sin_fecha(fecha))
    return fecha


def paquetes_de_la_entrada(publicacion, compilacion):
    """Los paquetes de las variantes de los guiones, con su variante, en el orden de la lista."""
    return [
        (variante, paquete_de(publicacion, nombre_del_paquete(plantilla, compilacion)))
        for variante, plantilla in PAQUETES_DE_LA_ENTRADA
    ]


def entrada_de_la_compilacion(compilacion, fecha, programator, listas, paquetes):
    """La entrada `[[compilacion]]` de la lista de compatibles, con la forma de las escritas a mano.

    `listas` es lo que escribe `programator --listas-del-motor`.
    """
    texto = (
        f'[[compilacion]]\nversion = "{compilacion}"\nfecha = "{fecha}"\n'
        f'programator = "{programator}"\n{listas}'
    )
    for variante, paquete in paquetes:
        texto += (
            f'\n[[compilacion.paquete]]\nvariante = "{variante}"\nnombre = "{paquete.nombre}"\n'
            f'sha256 = "{paquete.sha256}"\nbytes = {paquete.bytes}\n'
        )
    return texto


def _numero_de(version):
    """El número de una compilación bNNNNN, para ordenarlas: como texto, b9999 iría tras b12977."""
    return int(version[len("b"):])


def listas_leidas(listas):
    """Las dos listas que escribe `--listas-del-motor`, leídas con `tomllib`.

    Falla, nombrando la lista, si alguna falta o está vacía: la extracción de las fuentes está rota
    y no hay entrada que componer.
    """
    try:
        datos = tomllib.loads(listas)
    except tomllib.TOMLDecodeError as fallo:
        raise FalloDelMotorDiario(texto_listas_que_no_son_toml(fallo)) from fallo
    leidas = {}
    for clave in CLAVES_DE_LAS_LISTAS:
        nombres = datos.get(clave)
        if not isinstance(nombres, list) or not nombres:
            raise FalloDelMotorDiario(texto_lista_vacia(clave))
        leidas[clave] = nombres
    return leidas


def nombres_que_faltan(leidas, lista_de_compatibles):
    """Los nombres de la última entrada de la lista (la de número más alto) que ya no salen.

    Devuelve `{"anterior": bNNNNN, "arquitecturas": [...], "pre_tokenizadores": [...]}`, en el
    orden de la entrada. Falla si en alguna lista faltan más del umbral: eso no es que llama.cpp
    haya retirado nombres, es que la extracción se ha roto.
    """
    entradas = tomllib.loads(lista_de_compatibles).get("compilacion", [])
    if not entradas:
        return {"anterior": None, **{clave: [] for clave in CLAVES_DE_LAS_LISTAS}}
    anterior = max(entradas, key=lambda entrada: _numero_de(entrada["version"]))
    faltan = {"anterior": anterior["version"]}
    for clave in CLAVES_DE_LAS_LISTAS:
        antes = anterior.get(clave, [])
        ahora = set(leidas[clave])
        que_faltan = [nombre for nombre in antes if nombre not in ahora]
        # faltan / antes > PORCENTAJE / 100, multiplicado por 100 para no comparar decimales.
        if len(que_faltan) * 100 > PORCENTAJE_MAXIMO_DE_NOMBRES_QUE_FALTAN * len(antes):
            raise FalloDelMotorDiario(
                texto_faltan_demasiados(clave, que_faltan, len(antes), anterior["version"])
            )
        faltan[clave] = que_faltan
    return faltan


def revisar_listas(listas, lista_de_compatibles):
    """Revisa lo que escribe `--listas-del-motor` antes de componer la entrada: falla si una lista
    está vacía o si faltan demasiados nombres, y si no, devuelve los que faltan."""
    return nombres_que_faltan(listas_leidas(listas), lista_de_compatibles)


def entorno_sin_claves(entorno):
    """Una copia de `entorno` sin las variables de `VARIABLES_CON_CLAVES`. Windows no distingue
    mayúsculas en los nombres de las variables: se comparan en mayúsculas."""
    return {nombre: valor for nombre, valor in entorno.items()
            if nombre.upper() not in VARIABLES_CON_CLAVES}


def sin_colores(salida):
    """`salida` sin los colores ni los enlaces de terminal: queda el texto que se lee."""
    return SECUENCIAS_DE_TERMINAL.sub("", salida)


def lista_con_la_entrada(lista, entrada):
    """La lista de compatibles con la entrada añadida al final, tras una línea en blanco."""
    return lista.rstrip("\n") + "\n\n" + entrada


def _paso(resultado):
    """Si un sistema llegó al final y la comprobación salió con 0."""
    return resultado.get("etapa") == ETAPA_HECHO and resultado.get("codigo") == 0


def de_que_es_el_fallo(etapa, fallo):
    """Si la excepción que paró la `etapa` acusa al motor, a una descarga alterada o a nada de eso.
    Las que no son del guion vienen de la red, del disco o de una respuesta sin lo esperado."""
    if isinstance(fallo, DescargaAlterada):
        return FALLO_DE_LA_DESCARGA
    if (isinstance(fallo, FalloAjeno) or not isinstance(fallo, FalloDelMotorDiario)
            or etapa in ETAPAS_AJENAS_AL_MOTOR):
        return FALLO_AJENO
    return FALLO_DEL_MOTOR


def fallos_de(resultados):
    """De qué son los fallos de los sistemas que no llegaron al final. Uno sin resultado no llegó a
    guardarlo (se cayó su ejecutor, por ejemplo): tampoco acusa al motor."""
    por_sistema = {resultado.get("sistema"): resultado for resultado in resultados}
    return {
        por_sistema[sistema].get(CLAVE_DEL_FALLO) or FALLO_DEL_MOTOR
        if sistema in por_sistema else FALLO_AJENO
        for sistema in SISTEMAS if not _paso(por_sistema.get(sistema, {}))
    }


def que_se_abre(resultados, llego_la_lista):
    """Qué se abre en GitHub: la petición si todo pasa y llegó la lista nueva; el aviso sin la
    lista si todo pasa pero no llegó, y el aviso sin comprobar si solo hay fallos ajenos al motor
    (en ninguno de los dos se ha visto que la compilación rompa nada); el de la descarga si alguna
    está alterada; el aviso de rotura si falla el motor."""
    fallos = fallos_de(resultados)
    if FALLO_DE_LA_DESCARGA in fallos:
        return ABRIR_EL_AVISO_DE_LA_DESCARGA
    if FALLO_DEL_MOTOR in fallos:
        return ABRIR_EL_AVISO
    if fallos:
        return ABRIR_EL_AVISO_SIN_COMPROBAR
    if not llego_la_lista:
        return ABRIR_EL_AVISO_SIN_LA_LISTA
    return ABRIR_LA_PETICION


def _final_de(salida):
    """Las últimas líneas de una salida, sin las comillas que cerrarían el bloque de código."""
    lineas = salida.replace("```", "'''").splitlines()
    return "\n".join(lineas[-LINEAS_MAXIMAS_DE_LA_SALIDA:])


def _cuenta_de_los_sistemas(resultados):
    por_sistema = {resultado.get("sistema"): resultado for resultado in resultados}
    partes = []
    for sistema in SISTEMAS:
        resultado = por_sistema.get(sistema)
        if resultado is None:
            partes.append(f"### {sistema}\n\n{SIN_RESULTADO}.\n")
            continue
        partes.append(
            f"### {sistema}\n\nEtapa: {resultado.get('etapa')}. "
            f"Código de salida: {resultado.get('codigo')}.\n\n"
            f"```\n{_final_de(str(resultado.get('salida', '')))}\n```\n"
        )
    return "\n".join(partes)


def _apartado_del_partido(compilacion, resultados):
    """El párrafo del aviso que dice en qué sistemas falla solo el modelo partido, o nada."""
    sistemas = [resultado["sistema"] for resultado in resultados
                if resultado.get("etapa") == ETAPA_COMPROBAR_PARTIDO]
    return f"{texto_falla_solo_el_partido(compilacion, sistemas)}\n\n" if sistemas else ""


def cuerpo_del_aviso(compilacion, estable, resultados, ejecucion):
    """El texto del aviso cuando algo no pasa."""
    return (
        f"La comprobación diaria del motor ha probado Programator con llama.cpp {compilacion} "
        f"(la compilación de la estable {estable}) y algo no pasa. Mientras este aviso siga "
        f"abierto, la comprobación no vuelve a probar {compilacion}.\n\n"
        f"{_apartado_del_partido(compilacion, resultados)}"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


def cuerpo_del_aviso_sin_la_lista(compilacion, estable, resultados, ejecucion):
    """El texto del aviso cuando los dos sistemas pasan pero no llegó la lista nueva."""
    return (
        f"La comprobación diaria del motor ha probado Programator con llama.cpp {compilacion} "
        f"(la compilación de la estable {estable}) en Linux y en Windows, con CPU, y pasa, pero "
        f"no ha llegado la lista nueva (el artefacto `{Path(LISTA_DE_COMPATIBLES).name}` del "
        f"trabajo de Linux), así que no se puede abrir la petición que la añade a "
        f"`{LISTA_DE_COMPATIBLES}`. No es un fallo de {compilacion}: la próxima ejecución la "
        f"vuelve a probar; también se puede lanzar el flujo a mano con esa compilación.\n\n"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


def cuerpo_del_aviso_sin_comprobar(compilacion, estable, resultados, ejecucion):
    """El texto del aviso cuando algo ajeno al motor no dejó terminar la comprobación."""
    return (
        f"La comprobación diaria del motor no ha podido terminar de probar Programator con llama.cpp "
        f"{compilacion} (la compilación de la estable {estable}). No se ha visto que "
        f"{compilacion} falle: lo que ha fallado es ajeno al motor (la red, GitHub, Hugging Face, el "
        f"disco, la compilación de Programator o partir el modelo con `llama-gguf-split`), y abajo "
        f"está qué. Sin la comprobación entera no se añade a `{LISTA_DE_COMPATIBLES}`. La próxima "
        f"ejecución la vuelve a probar, y este aviso se cierra solo cuando termine.\n\n"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


def cuerpo_del_aviso_de_la_descarga(compilacion, estable, resultados, ejecucion):
    """El texto del aviso cuando una descarga completa no es la publicada."""
    return (
        f"Al probar llama.cpp {compilacion} (la compilación de la estable {estable}), una descarga "
        f"ha llegado entera pero no es la que publica su origen: no coincide su huella o le sobran "
        f"bytes. No es una descarga cortada. No se ha usado. Puede que hayan cambiado el fichero "
        f"publicado o que alguien lo haya alterado: míralo antes de volver a probar. Mientras este "
        f"aviso siga abierto, la comprobación no vuelve a probar {compilacion}.\n\n"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


# El título y el texto de cada aviso.
AVISOS = {
    ABRIR_EL_AVISO: (TITULO_DEL_AVISO, cuerpo_del_aviso),
    ABRIR_EL_AVISO_SIN_LA_LISTA: (TITULO_DEL_AVISO_SIN_LA_LISTA, cuerpo_del_aviso_sin_la_lista),
    ABRIR_EL_AVISO_SIN_COMPROBAR: (TITULO_DEL_AVISO_SIN_COMPROBAR, cuerpo_del_aviso_sin_comprobar),
    ABRIR_EL_AVISO_DE_LA_DESCARGA: (TITULO_DEL_AVISO_DE_LA_DESCARGA,
                                    cuerpo_del_aviso_de_la_descarga),
}


def _apartado_de_los_que_faltan(compilacion, resultados):
    """El apartado de la petición con los nombres de la última entrada que ya no salen, o nada si
    no falta ninguno. Solo el resultado de Linux, que es el que saca las listas, los trae."""
    for resultado in resultados:
        faltan = resultado.get(CLAVE_DE_LOS_QUE_FALTAN) or {}
        lineas = [
            f"- `{clave}`: " + ", ".join(f"`{nombre}`" for nombre in faltan[clave])
            for clave in CLAVES_DE_LAS_LISTAS
            if faltan.get(clave)
        ]
        if lineas:
            return (
                f"## {APARTADO_DE_LOS_QUE_FALTAN}\n\n"
                f"Estos nombres están en la entrada {faltan.get('anterior')} y no salen en las "
                f"fuentes de {compilacion}. llama.cpp puede haberlos retirado de verdad, pero "
                f"compruébalo antes de aceptar la petición: un Programator que adopte {compilacion} "
                f"dirá que no carga los modelos que los usan.\n\n" + "\n".join(lineas) + "\n\n"
            )
    return ""


def cuerpo_de_la_peticion(compilacion, estable, resultados, ejecucion):
    """El texto de la petición de cambio cuando todo pasa, con el apartado de los nombres que ya no
    están si falta alguno."""
    return (
        f"La comprobación diaria del motor ha probado Programator con llama.cpp {compilacion} "
        f"(la compilación de la estable {estable}) en Linux y en Windows, con CPU, con el "
        f"modelo en un fichero y partido en varios, y pasa. Esta petición añade {compilacion} a "
        f"`{LISTA_DE_COMPATIBLES}`, con sus listas y las huellas de sus paquetes. Hasta que se acepte, ningún Programator la adopta.\n\n"
        f"GitHub no lanza el flujo de verificación con una petición abierta por el GITHUB_TOKEN "
        f"de otro flujo: lánzalo a mano sobre la rama `{RAMA_DE_LA_PETICION.format(compilacion=compilacion)}` "
        f"antes de aceptarla.\n\n"
        f"{_apartado_de_los_que_faltan(compilacion, resultados)}"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


# ------------------------------------------------------------------------------------------------
# Entrada y salida: red, disco y procesos
# ------------------------------------------------------------------------------------------------


def _peticion(direccion, cabeceras=None):
    return urllib.request.Request(direccion, headers={"User-Agent": AGENTE_HTTP, **(cabeceras or {})})


def _abrir(peticion):
    """La respuesta a `peticion`. Una dirección que no existe se dice con su nombre."""
    try:
        return urllib.request.urlopen(peticion, timeout=TIEMPO_DE_ESPERA_DE_LA_RED)
    except urllib.error.HTTPError as fallo:
        if fallo.code != HTTP_NO_ESTA:
            raise
        fallo.close()
        raise FalloAjeno(texto_direccion_que_no_esta(peticion.full_url)) from fallo


def leer_api(ruta):
    """Un JSON de la API de GitHub, con el GITHUB_TOKEN del flujo si lo hay."""
    cabeceras = {"Accept": "application/vnd.github+json", "X-GitHub-Api-Version": VERSION_DE_LA_API}
    if os.environ.get("GITHUB_TOKEN"):
        cabeceras["Authorization"] = f"Bearer {os.environ['GITHUB_TOKEN']}"
    with _abrir(_peticion(f"{API_DE_GITHUB}{ruta}", cabeceras)) as respuesta:
        return json.load(respuesta)


def leer_texto(direccion, bytes_maximos=None):
    """El texto de una dirección pública."""
    with _abrir(_peticion(direccion)) as respuesta:
        datos = respuesta.read(bytes_maximos + 1 if bytes_maximos else -1)
    if bytes_maximos and len(datos) > bytes_maximos:
        raise FalloDelMotorDiario(texto_fichero_demasiado_grande(direccion, bytes_maximos))
    return datos.decode("utf-8")


def bajar(paquete, destino):
    """Baja `paquete` a `destino` y comprueba su tamaño y su huella; si no casan, lo borra."""
    destino.parent.mkdir(parents=True, exist_ok=True)
    resumen = hashlib.sha256()
    bytes_bajados = 0
    with _abrir(_peticion(paquete.direccion)) as respuesta, open(destino, "wb") as fichero:
        while bloque := respuesta.read(BLOQUE_DE_DESCARGA):
            resumen.update(bloque)
            bytes_bajados += len(bloque)
            fichero.write(bloque)
    try:
        comprobar_descarga(paquete, resumen.hexdigest(), bytes_bajados)
    except FalloDelMotorDiario:
        destino.unlink()
        raise
    return destino


def descomprimir(archivo, destino):
    """Descomprime un zip o un tar.gz en `destino`, sin dejar que nada salga de esa carpeta.

    `archivo` ya tiene comprobada su huella: si está roto, lo está lo publicado, y falla acusando a
    la compilación. Un fallo del sistema (`es_del_sistema`), como un disco lleno, sale tal cual."""
    destino.mkdir(parents=True, exist_ok=True)
    try:
        _extraer(archivo, destino.resolve())
    except FalloDelMotorDiario:
        raise
    except Exception as fallo:
        if es_del_sistema(fallo):
            raise
        raise FalloDelMotorDiario(texto_no_se_descomprime(archivo.name, fallo)) from fallo


def _extraer(archivo, raiz):
    """Saca en la carpeta `raiz` lo que trae `archivo`, según su nombre."""
    if archivo.name.endswith(".zip"):
        with zipfile.ZipFile(archivo) as comprimido:
            for nombre in comprimido.namelist():
                ruta = (raiz / nombre).resolve()
                if ruta != raiz and raiz not in ruta.parents:
                    raise FalloDelMotorDiario(texto_ruta_que_sale_de_su_carpeta(archivo.name, nombre))
            comprimido.extractall(raiz)
        return
    with tarfile.open(archivo) as comprimido:
        comprimido.extractall(raiz, filter="data")


def buscar_binario(carpeta, nombre):
    """El primer fichero llamado `nombre` dentro de `carpeta`, a cualquier profundidad."""
    for ruta in sorted(carpeta.rglob(nombre)):
        if ruta.is_file():
            return ruta
    raise FalloDelMotorDiario(texto_paquete_sin_el_binario(nombre))


def binario_del_paquete(carpeta, nombre):
    """El programa `nombre` del paquete descomprimido en `carpeta`, con permiso para ejecutarlo."""
    binario = buscar_binario(carpeta / "motor", nombre)
    binario.chmod(binario.stat().st_mode | 0o755)
    return binario


def ejecutar(orden, tiempo_maximo, entorno=None):
    """Lanza `orden` sin shell y devuelve su código y su salida (la normal y la de error), sin
    colores.

    Sin `entorno`, la orden recibe el del guion sin las claves (`entorno_sin_claves`): así ni
    `cargo` ni Programator ni el motor que este lanza las ven. Solo `gh` y `git` pasan el suyo.
    """
    if entorno is None:
        entorno = entorno_sin_claves(os.environ)
    with subprocess.Popen(orden, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                          encoding="utf-8", errors="replace", env=entorno,
                          start_new_session=EN_SU_PROPIA_SESION) as proceso:
        try:
            salida, errores = proceso.communicate(timeout=tiempo_maximo)
        except subprocess.TimeoutExpired as fallo:
            matar_con_lo_que_lanzo(proceso)
            raise FalloAjeno(texto_orden_sin_terminar(orden[0], tiempo_maximo)) from fallo
    return proceso.returncode, sin_colores(salida + errores)


def matar_con_lo_que_lanzo(proceso):
    """Mata a `proceso` y, en Linux, a todo su grupo (killpg(3),
    https://man7.org/linux/man-pages/man3/killpg.3.html), y lo recoge. Lo que ya terminó no
    importa. No lee lo que quede en sus tuberías: algo que se saliera del grupo podría tenerlas
    abiertas y la lectura no acabaría."""
    if EN_SU_PROPIA_SESION:
        try:
            os.killpg(proceso.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    else:
        proceso.kill()
    proceso.wait()


def escribir_salida_del_flujo(valores):
    """Deja `valores` como salidas del paso (GITHUB_OUTPUT) y los cuenta en el registro."""
    for clave, valor in valores.items():
        print(linea_de_salida_del_flujo(clave, valor))
    ruta = os.environ.get("GITHUB_OUTPUT")
    if ruta:
        with open(ruta, "a", encoding="utf-8") as salida:
            for clave, valor in valores.items():
                salida.write(linea_de_salida_del_flujo(clave, valor) + "\n")


def gh(*argumentos):
    """Una orden de `gh` sobre el repositorio del flujo, con `GH_TOKEN` en su entorno; falla si
    sale con error."""
    codigo, salida = ejecutar(["gh", *argumentos], TIEMPO_MAXIMO_DE_GH_Y_GIT, dict(os.environ))
    if codigo != 0:
        raise FalloDelMotorDiario(texto_fallo_de_gh(argumentos, salida))
    return salida


def git(*argumentos):
    """Una orden de `git` en el repositorio del flujo, con su entorno; falla si sale con error."""
    codigo, salida = ejecutar(["git", *argumentos], TIEMPO_MAXIMO_DE_GH_Y_GIT, dict(os.environ))
    if codigo != 0:
        raise FalloDelMotorDiario(texto_fallo_de_git(argumentos, salida))
    return salida


def abiertos(tipo):
    """Los avisos (`issue`) o las peticiones (`pr`) abiertos del repositorio, con número, título y autor."""
    return json.loads(gh(tipo, "list", "--state", "open", "--limit", str(ABIERTOS_QUE_SE_MIRAN),
                         "--json", "number,title,author"))


# ------------------------------------------------------------------------------------------------
# Las tres órdenes
# ------------------------------------------------------------------------------------------------


def consultar(argumentos):
    """¿Hay que comprobar? La compilación pedida a mano, o la de la última estable."""
    a_mano = bool(argumentos.compilacion)
    if a_mano:
        compilacion = compilacion_de_la_estable(argumentos.compilacion)
        estable = ESTABLE_PEDIDA_A_MANO
    else:
        publicacion = leer_api(f"/repos/{REPOSITORIO_DE_LLAMA}/releases/latest")
        estable = publicacion["tag_name"]
        fichero = paquete_de(publicacion, FICHERO_DE_LA_COMPILACION)
        texto = leer_texto(fichero.direccion, BYTES_MAXIMOS_DEL_FICHERO_DE_LA_COMPILACION)
        datos = texto.encode("utf-8")
        comprobar_descarga(fichero, hashlib.sha256(datos).hexdigest(), len(datos))
        compilacion = compilacion_de_la_estable(texto)
    versiones = versiones_de_la_lista(Path(LISTA_DE_COMPATIBLES).read_text(encoding="utf-8"))
    titulos = [abierto["title"] for abierto in solo_los_del_flujo(abiertos("issue"))]
    comprobar, motivo = hay_que_comprobar(compilacion, versiones, titulos, a_mano)
    print(motivo)
    escribir_salida_del_flujo({"compilacion": compilacion, "estable": estable,
                               "comprobar": "true" if comprobar else "false"})


def preparar(sistema, compilacion, carpeta):
    """Baja y comprueba el motor de CPU y el modelo. Devuelve el binario y el modelo."""
    publicacion = leer_api(f"/repos/{REPOSITORIO_DE_LLAMA}/releases/tags/{compilacion}")
    motor = paquete_de(publicacion, nombre_del_paquete(PAQUETES_DE_CPU[sistema], compilacion))
    archivo = bajar(motor, carpeta / "descargas" / motor.nombre)
    descomprimir(archivo, carpeta / "motor")
    binario = binario_del_paquete(carpeta, BINARIO_DEL_MOTOR[sistema])
    modelo = Paquete(
        MODELO_FICHERO,
        DESCARGA_DE_HUGGING_FACE.format(repositorio=MODELO_REPOSITORIO, revision=MODELO_REVISION,
                                        fichero=MODELO_FICHERO),
        MODELO_SHA256,
        MODELO_BYTES,
    )
    return binario, bajar(modelo, carpeta / "modelo" / MODELO_FICHERO), publicacion


def compilar():
    codigo, salida = ejecutar(["cargo", "build", "--release", "--locked"], TIEMPO_MAXIMO_DE_LA_COMPILACION)
    if codigo != 0:
        raise FalloDelMotorDiario(salida)


def partir(sistema, modelo, carpeta):
    """Parte `modelo` en varios ficheros con el `llama-gguf-split` del paquete y devuelve la primera
    parte, que es la que se le da al motor: él busca las demás a su lado."""
    programa = binario_del_paquete(carpeta, BINARIO_DE_PARTIR[sistema])
    partes = carpeta / CARPETA_DE_LAS_PARTES
    shutil.rmtree(partes, ignore_errors=True)
    partes.mkdir()
    codigo, salida = ejecutar(
        [str(programa), "--split", "--split-max-tensors", str(TENSORES_MAXIMOS_POR_PARTE),
         str(modelo), str(partes / PREFIJO_DE_LAS_PARTES)], TIEMPO_MAXIMO_DE_PARTIR)
    if codigo != 0:
        raise FalloDelMotorDiario(texto_no_se_parte(codigo, salida))
    return partes / primera_parte([parte.name for parte in partes.iterdir()])


def nueva_lista(programator, compilacion, publicacion, carpeta):
    """Saca las listas de las fuentes, las revisa, compone la lista con la entrada nueva, la deja en
    el repositorio y comprueba que Programator la lee. Devuelve su texto y los nombres de la última
    entrada que ya no salen. Falla, sin tocar la lista, si la revisión da la extracción por rota."""
    fuentes = carpeta / "fuentes"
    for fuente in FUENTES_DE_LAS_LISTAS:
        texto = leer_texto(FUENTES_EN_GITHUB.format(repositorio=REPOSITORIO_DE_LLAMA,
                                                     compilacion=compilacion, fuente=fuente))
        (fuentes / fuente).parent.mkdir(parents=True, exist_ok=True)
        (fuentes / fuente).write_text(texto, encoding="utf-8", newline="")
    codigo, listas = ejecutar([str(programator), "--listas-del-motor", str(fuentes)],
                              TIEMPO_MAXIMO_DE_LAS_LISTAS)
    if codigo != 0:
        raise FalloDelMotorDiario(listas)
    lista = Path(LISTA_DE_COMPATIBLES)
    anterior = lista.read_text(encoding="utf-8")
    faltan = revisar_listas(listas, anterior)
    entrada = entrada_de_la_compilacion(
        compilacion,
        fecha_de_publicacion(publicacion),
        version_de_programator(Path(CARGO_TOML).read_text(encoding="utf-8")),
        listas,
        paquetes_de_la_entrada(publicacion, compilacion),
    )
    texto = lista_con_la_entrada(anterior, entrada)
    lista.write_text(texto, encoding="utf-8", newline="")
    # Las pruebas del módulo leen la lista incluida en la compilación: si la entrada no vale, fallan.
    codigo, salida = ejecutar(["cargo", "test", "--locked", "--lib", "motor::compilacion"],
                              TIEMPO_MAXIMO_DE_LA_COMPILACION)
    if codigo != 0:
        clase = FalloDelMotorDiario if SENAL_DE_PRUEBAS_EN_ROJO in salida else FalloAjeno
        raise clase(salida)
    return texto, faltan


def comprobar_un_modelo(resultado, etapa, encabezado, orden):
    """Lanza la `orden` de `--comprobar-motor`, deja en `resultado` la etapa, el código y su tabla
    detrás de lo que hubiera, y devuelve si pasó. Aquí no terminar a tiempo sí es del motor."""
    resultado["etapa"], resultado["codigo"] = etapa, None
    try:
        codigo, salida = ejecutar(orden, TIEMPO_MAXIMO_DE_LA_COMPROBACION)
    except FalloAjeno as fallo:
        raise FalloDelMotorDiario(str(fallo)) from fallo
    resultado["codigo"] = codigo
    resultado["salida"] = f"{resultado['salida']}\n\n{texto_tabla_de(encabezado, salida)}".strip()
    return codigo == 0


def comprobar_partido(resultado, sistema, modelo, carpeta, orden_con):
    """Parte el modelo y lo comprueba con su primera parte. `orden_con` da la orden para un modelo.
    Las partes se borran siempre: ocupan lo que el modelo, y detrás aún se compila."""
    resultado["etapa"] = ETAPA_PARTIR
    try:
        primera = partir(sistema, modelo, carpeta)
        return comprobar_un_modelo(resultado, ETAPA_COMPROBAR_PARTIDO, MODELO_PARTIDO,
                                   orden_con(primera))
    finally:
        shutil.rmtree(carpeta / CARPETA_DE_LAS_PARTES, ignore_errors=True)


def pasar_las_etapas(argumentos, compilacion, resultado):
    """Las etapas de un sistema, en orden, hasta la primera que no pase. Va anotando en `resultado`
    por dónde va; un fallo que impide seguir sale como excepción."""
    sistema, carpeta = argumentos.sistema, Path(argumentos.carpeta)
    binario, modelo, publicacion = preparar(sistema, compilacion, carpeta)
    resultado["etapa"] = ETAPA_COMPILAR
    compilar()
    programator = Path(PROGRAMATOR_COMPILADO[sistema])

    def orden_con(fichero):
        return [str(programator), "--comprobar-motor", str(binario), str(fichero)]

    if not comprobar_un_modelo(resultado, ETAPA_COMPROBAR, MODELO_ENTERO, orden_con(modelo)):
        return
    if not comprobar_partido(resultado, sistema, modelo, carpeta, orden_con):
        return
    if argumentos.entrada:
        resultado["etapa"] = ETAPA_LISTAS
        texto, resultado[CLAVE_DE_LOS_QUE_FALTAN] = nueva_lista(
            programator, compilacion, publicacion, carpeta)
        Path(argumentos.entrada).write_text(texto, encoding="utf-8", newline="")
    resultado["etapa"] = ETAPA_HECHO


def comprobar(argumentos):
    """El trabajo de un sistema. Deja siempre su resultado; sale con 1 si no llega al final."""
    compilacion = compilacion_de_la_estable(argumentos.compilacion)
    resultado = {"sistema": argumentos.sistema, "compilacion": compilacion,
                 "etapa": ETAPA_PREPARAR, "codigo": None, "salida": "", CLAVE_DEL_FALLO: None}
    try:
        pasar_las_etapas(argumentos, compilacion, resultado)
        if not _paso(resultado):
            resultado[CLAVE_DEL_FALLO] = FALLO_DEL_MOTOR
    except FALLOS_QUE_SE_CUENTAN as fallo:
        resultado[CLAVE_DEL_FALLO] = de_que_es_el_fallo(resultado["etapa"], fallo)
        resultado["salida"] = texto_salida_con_el_fallo(resultado["salida"], fallo)
    Path(argumentos.resultado).write_text(json.dumps(resultado, ensure_ascii=False, indent=2),
                                          encoding="utf-8")
    print(resultado["salida"])
    print(texto_etapa_y_codigo(resultado["etapa"], resultado["codigo"]))
    return 0 if resultado["etapa"] == ETAPA_HECHO else 1


def informar(argumentos):
    """Abre o pone al día la petición de cambio, si todo pasa, o el aviso, si algo falla, y cierra
    los avisos pasajeros de antes que ya no hacen falta."""
    compilacion = compilacion_de_la_estable(argumentos.compilacion)
    carpeta = Path(argumentos.resultados)
    # Si ningún sistema llegó a guardar su resultado, la carpeta ni existe: es un aviso igual.
    carpeta.mkdir(parents=True, exist_ok=True)
    resultados = [json.loads(ruta.read_text(encoding="utf-8"))
                  for ruta in sorted(carpeta.rglob("resultado-*.json"))]
    entradas = sorted(carpeta.rglob(Path(LISTA_DE_COMPATIBLES).name))
    ejecucion = direccion_de_la_ejecucion(os.environ)
    cuerpo = carpeta / "cuerpo.md"
    que = que_se_abre(resultados, bool(entradas))
    if que == ABRIR_LA_PETICION:
        cuerpo.write_text(cuerpo_de_la_peticion(compilacion, argumentos.estable, resultados, ejecucion),
                          encoding="utf-8")
        abrir_la_peticion(compilacion, entradas[0], cuerpo)
    else:
        titulo, texto = AVISOS[que]
        cuerpo.write_text(texto(compilacion, argumentos.estable, resultados, ejecucion),
                          encoding="utf-8")
        abrir_el_aviso(titulo.format(compilacion=compilacion), cuerpo)
    for numero, comentario in avisos_que_cerrar(abiertos("issue"), compilacion, que, ejecucion):
        gh("issue", "close", str(numero), "--comment", comentario)
    return 0


def abrir_la_peticion(compilacion, lista_nueva, cuerpo):
    """Sube la lista nueva a su rama y abre la petición, o pone al día la que el flujo ya tenga
    abierta."""
    rama = RAMA_DE_LA_PETICION.format(compilacion=compilacion)
    titulo = TITULO_DE_LA_PETICION.format(compilacion=compilacion)
    git("switch", "-C", rama)
    shutil.copyfile(lista_nueva, LISTA_DE_COMPATIBLES)
    git("add", LISTA_DE_COMPATIBLES)
    git("-c", f"user.name={AUTOR_DEL_COMMIT}", "-c", f"user.email={CORREO_DEL_AUTOR}",
        "commit", "-m", mensaje_del_commit(titulo))
    git("push", "--force", "origin", f"HEAD:refs/heads/{rama}")
    numero = numero_del_abierto(solo_los_del_flujo(abiertos("pr")), titulo)
    if numero is None:
        gh("pr", "create", "--head", rama, "--title", titulo, "--body-file", str(cuerpo))
    else:
        gh("pr", "edit", str(numero), "--body-file", str(cuerpo))


def abrir_el_aviso(titulo, cuerpo):
    """Abre el aviso con ese título, o pone al día el que el flujo ya tenga abierto con el mismo."""
    numero = numero_del_abierto(solo_los_del_flujo(abiertos("issue")), titulo)
    if numero is None:
        gh("issue", "create", "--title", titulo, "--body-file", str(cuerpo))
    else:
        gh("issue", "edit", str(numero), "--body-file", str(cuerpo))


def main():
    analizador = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ordenes = analizador.add_subparsers(dest="orden", required=True)
    o_consultar = ordenes.add_parser("consultar")
    o_consultar.add_argument("--compilacion", default="")
    o_comprobar = ordenes.add_parser("comprobar")
    o_comprobar.add_argument("--sistema", choices=SISTEMAS, required=True)
    o_comprobar.add_argument("--compilacion", required=True)
    o_comprobar.add_argument("--carpeta", required=True)
    o_comprobar.add_argument("--resultado", required=True)
    o_comprobar.add_argument("--entrada", default="")
    o_informar = ordenes.add_parser("informar")
    o_informar.add_argument("--compilacion", required=True)
    o_informar.add_argument("--estable", required=True)
    o_informar.add_argument("--resultados", required=True)
    argumentos = analizador.parse_args()
    try:
        if argumentos.orden == "consultar":
            consultar(argumentos)
            return 0
        if argumentos.orden == "comprobar":
            return comprobar(argumentos)
        return informar(argumentos)
    except FalloDelMotorDiario as fallo:
        print(texto_fallo_en_el_registro(fallo), file=sys.stderr)
        return 1
    except FALLOS_QUE_SE_CUENTAN as fallo:
        print(texto_fallo_ajeno_en_el_registro(fallo), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
