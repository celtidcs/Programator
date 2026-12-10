"""La comprobación diaria del motor: prueba Programator contra la compilación de llama.cpp de la
última versión estable y lo cuenta en GitHub.

La lanza el flujo `.github/workflows/motor-diario.yml`, en tres órdenes, una por trabajo:

    consultar   ¿Hay una estable nueva que comprobar? Escribe la respuesta para el flujo.
    comprobar   En un sistema: baja el motor de CPU y el modelo pequeño, comprueba su huella antes
                de usarlos, compila Programator y lanza `--comprobar-motor`. En Linux saca además
                las listas de las fuentes y compone la entrada nueva de la lista de compatibles.
    informar    Con los resultados de los dos sistemas, abre o pone al día una sola petición de
                cambio (si todo pasa) o un solo aviso (si algo falla).

Solo usa la biblioteca estándar de Python y, para escribir en GitHub, la orden `gh` de los
ejecutores. No ejecuta nada bajado sin comprobar antes su huella contra la que publica su origen.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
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
# cuyos paquetes usa (v1.1.1 publica «b12977»).
FICHERO_DE_LA_COMPILACION = "nightly-tag.txt"
# Lo más que puede ocupar ese fichero: «b12977» y el salto de línea son 7 bytes.
BYTES_MAXIMOS_DEL_FICHERO_DE_LA_COMPILACION = 64
# Cómo nombra llama.cpp sus compilaciones (https://github.com/ggml-org/llama.cpp/releases).
FORMA_DE_LA_COMPILACION = re.compile(r"b[0-9]+")

# El paquete de CPU de cada sistema: los ejecutores de GitHub no tienen tarjeta gráfica. Nombres de
# la publicación b12977 (https://github.com/ggml-org/llama.cpp/releases/tag/b12977).
PAQUETES_DE_CPU = {
    "linux": "llama-{compilacion}-bin-ubuntu-x64.tar.gz",
    "windows": "llama-{compilacion}-bin-win-cpu-x64.zip",
}
# El motor dentro de cada paquete.
BINARIO_DEL_MOTOR = {"linux": "llama-server", "windows": "llama-server.exe"}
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

# Las fuentes de llama.cpp de donde salen las listas: las que lee «--listas-del-motor» dentro de
# su carpeta, bajadas de la etiqueta de la compilación.
FUENTES_DE_LAS_LISTAS = ("src/llama-arch.cpp", "src/llama-vocab.cpp")
FUENTES_EN_GITHUB = "https://raw.githubusercontent.com/{repositorio}/{compilacion}/{fuente}"

# La lista de compilaciones comprobadas, desde la raíz del repositorio.
LISTA_DE_COMPATIBLES = "motor/compatibles.toml"
CARGO_TOML = "Cargo.toml"

# Los títulos y la rama: con ellos se busca lo abierto, para no abrir nunca dos veces lo mismo.
TITULO_DEL_AVISO = "llama.cpp {compilacion} rompe Programator"
TITULO_DE_LA_PETICION = "llama.cpp {compilacion} comprobado"
RAMA_DE_LA_PETICION = "motor-diario/{compilacion}"
# Cuántos abiertos se miran al buscar: de sobra para un repositorio con pocos avisos.
ABIERTOS_QUE_SE_MIRAN = 200

# El autor de los commits del flujo: el usuario del GITHUB_TOKEN, como documenta actions/checkout
# (https://github.com/actions/checkout#push-a-commit-using-the-built-in-token).
AUTOR_DEL_COMMIT = "github-actions[bot]"
CORREO_DEL_AUTOR = "41898282+github-actions[bot]@users.noreply.github.com"

# Cómo se presenta este guion a los servidores.
AGENTE_HTTP = "programator-motor-diario"

# Tiempos máximos, en segundos: de cada petición de red, de la compilación de Programator y de la
# comprobación del motor. Una comprobación con un modelo de 0,6B en CPU tarda minutos; el tope
# evita que un motor colgado agote las seis horas de un ejecutor.
TIEMPO_DE_ESPERA_DE_LA_RED = 120
TIEMPO_MAXIMO_DE_LA_COMPILACION = 3600
TIEMPO_MAXIMO_DE_LA_COMPROBACION = 1800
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
ETAPA_LISTAS = "listas"
ETAPA_HECHO = "hecho"

ALGORITMO_DE_LA_HUELLA = "sha256:"
LARGO_DE_LA_HUELLA = 64
FORMA_DE_LA_FECHA = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")


class FalloDelMotorDiario(Exception):
    """Algo que impide seguir, dicho para quien lea el registro del flujo o el aviso."""


class Paquete(NamedTuple):
    """Un fichero publicado, con lo que se espera de él al bajarlo."""

    nombre: str
    direccion: str
    sha256: str
    bytes: int


# ------------------------------------------------------------------------------------------------
# Lógica que decide (pura)
# ------------------------------------------------------------------------------------------------


def compilacion_de_la_estable(texto):
    """La compilación bNNNNN que nombra el `nightly-tag.txt` de una estable."""
    compilacion = texto.strip()
    if not FORMA_DE_LA_COMPILACION.fullmatch(compilacion):
        raise FalloDelMotorDiario(
            f"«{FICHERO_DE_LA_COMPILACION}» no nombra una compilación bNNNNN: «{compilacion}»"
        )
    return compilacion


def huella_del_digest(digest):
    """La huella SHA-256 en minúscula de un `assets[].digest` de la API de GitHub."""
    if not digest or not digest.startswith(ALGORITMO_DE_LA_HUELLA):
        raise FalloDelMotorDiario(f"el paquete no publica una huella SHA-256: «{digest}»")
    huella = digest[len(ALGORITMO_DE_LA_HUELLA):].lower()
    if len(huella) != LARGO_DE_LA_HUELLA or not all(c in "0123456789abcdef" for c in huella):
        raise FalloDelMotorDiario(f"la huella publicada no es SHA-256: «{digest}»")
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
    raise FalloDelMotorDiario(f"la publicación no trae «{nombre}»")


def nombre_del_paquete(plantilla, compilacion):
    """El nombre de un paquete de `compilacion` según su plantilla."""
    return plantilla.format(compilacion=compilacion)


def comprobar_descarga(paquete, huella, bytes_bajados):
    """Falla si lo bajado no es lo publicado: ni se descomprime ni se ejecuta."""
    if bytes_bajados != paquete.bytes:
        raise FalloDelMotorDiario(
            f"«{paquete.nombre}» pesa {bytes_bajados} bytes y se esperaban {paquete.bytes}"
        )
    if huella != paquete.sha256:
        raise FalloDelMotorDiario(
            f"la huella de «{paquete.nombre}» es {huella} y se esperaba {paquete.sha256}"
        )


def versiones_de_la_lista(texto):
    """Las compilaciones que ya están en la lista de compatibles."""
    return {entrada["version"] for entrada in tomllib.loads(texto).get("compilacion", [])}


def hay_que_comprobar(compilacion, versiones, titulos_abiertos, a_mano):
    """Si hay que comprobar `compilacion`, y por qué. A mano se comprueba siempre."""
    if a_mano:
        return True, f"{compilacion} pedida a mano"
    if compilacion in versiones:
        return False, f"{compilacion} ya está en {LISTA_DE_COMPATIBLES}"
    if TITULO_DEL_AVISO.format(compilacion=compilacion) in titulos_abiertos:
        return False, f"{compilacion} ya tiene su aviso abierto"
    return True, f"{compilacion} es nueva"


def numero_del_abierto(abiertos, titulo):
    """El número del aviso o la petición abierta con ese título exacto, o None."""
    for abierto in abiertos:
        if abierto.get("title") == titulo:
            return abierto.get("number")
    return None


def version_de_programator(cargo_toml):
    """La versión de Programator que se compila, de su `Cargo.toml`."""
    return tomllib.loads(cargo_toml)["package"]["version"]


def fecha_de_publicacion(publicacion):
    """El día (AAAA-MM-DD, UTC) en que se publicó la compilación."""
    fecha = str(publicacion.get("published_at", ""))[:10]
    if not FORMA_DE_LA_FECHA.fullmatch(fecha):
        raise FalloDelMotorDiario(f"la publicación no trae fecha: «{fecha}»")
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


def lista_con_la_entrada(lista, entrada):
    """La lista de compatibles con la entrada añadida al final, tras una línea en blanco."""
    return lista.rstrip("\n") + "\n\n" + entrada


def todo_bien(resultados):
    """Si los dos sistemas llegaron al final y la comprobación salió con 0."""
    por_sistema = {resultado.get("sistema"): resultado for resultado in resultados}
    return all(
        por_sistema.get(sistema, {}).get("etapa") == ETAPA_HECHO
        and por_sistema.get(sistema, {}).get("codigo") == 0
        for sistema in SISTEMAS
    )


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


def cuerpo_del_aviso(compilacion, estable, resultados, ejecucion):
    """El texto del aviso cuando algo no pasa."""
    return (
        f"La comprobación diaria del motor ha probado Programator con llama.cpp {compilacion} "
        f"(la compilación de la estable {estable}) y algo no pasa. Mientras este aviso siga "
        f"abierto, la comprobación no vuelve a probar {compilacion}.\n\n"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


def cuerpo_de_la_peticion(compilacion, estable, resultados, ejecucion):
    """El texto de la petición de cambio cuando todo pasa."""
    return (
        f"La comprobación diaria del motor ha probado Programator con llama.cpp {compilacion} "
        f"(la compilación de la estable {estable}) en Linux y en Windows, con CPU, y pasa. Esta "
        f"petición añade {compilacion} a `{LISTA_DE_COMPATIBLES}`, con sus listas y las huellas "
        f"de sus paquetes. Hasta que se acepte, ningún Programator la adopta.\n\n"
        f"GitHub no lanza el flujo de verificación con una petición abierta por el GITHUB_TOKEN "
        f"de otro flujo: lánzalo a mano sobre la rama `{RAMA_DE_LA_PETICION.format(compilacion=compilacion)}` "
        f"antes de aceptarla.\n\n"
        f"Ejecución: {ejecucion}\n\n{_cuenta_de_los_sistemas(resultados)}"
    )


# ------------------------------------------------------------------------------------------------
# Entrada y salida: red, disco y procesos
# ------------------------------------------------------------------------------------------------


def _peticion(direccion, cabeceras=None):
    return urllib.request.Request(direccion, headers={"User-Agent": AGENTE_HTTP, **(cabeceras or {})})


def leer_api(ruta):
    """Un JSON de la API de GitHub, con el GITHUB_TOKEN del flujo si lo hay."""
    cabeceras = {"Accept": "application/vnd.github+json", "X-GitHub-Api-Version": VERSION_DE_LA_API}
    if os.environ.get("GITHUB_TOKEN"):
        cabeceras["Authorization"] = f"Bearer {os.environ['GITHUB_TOKEN']}"
    with urllib.request.urlopen(_peticion(f"{API_DE_GITHUB}{ruta}", cabeceras),
                                timeout=TIEMPO_DE_ESPERA_DE_LA_RED) as respuesta:
        return json.load(respuesta)


def leer_texto(direccion, bytes_maximos=None):
    """El texto de una dirección pública."""
    with urllib.request.urlopen(_peticion(direccion), timeout=TIEMPO_DE_ESPERA_DE_LA_RED) as respuesta:
        datos = respuesta.read(bytes_maximos + 1 if bytes_maximos else -1)
    if bytes_maximos and len(datos) > bytes_maximos:
        raise FalloDelMotorDiario(f"«{direccion}» ocupa más de {bytes_maximos} bytes")
    return datos.decode("utf-8")


def bajar(paquete, destino):
    """Baja `paquete` a `destino` y comprueba su tamaño y su huella; si no casan, lo borra."""
    destino.parent.mkdir(parents=True, exist_ok=True)
    resumen = hashlib.sha256()
    bytes_bajados = 0
    with urllib.request.urlopen(_peticion(paquete.direccion),
                                timeout=TIEMPO_DE_ESPERA_DE_LA_RED) as respuesta, open(destino, "wb") as fichero:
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
    """Descomprime un zip o un tar.gz en `destino`, sin dejar que nada salga de esa carpeta."""
    destino.mkdir(parents=True, exist_ok=True)
    raiz = destino.resolve()
    if archivo.name.endswith(".zip"):
        with zipfile.ZipFile(archivo) as comprimido:
            for nombre in comprimido.namelist():
                ruta = (raiz / nombre).resolve()
                if ruta != raiz and raiz not in ruta.parents:
                    raise FalloDelMotorDiario(f"«{archivo.name}» trae una ruta que sale de su carpeta: «{nombre}»")
            comprimido.extractall(raiz)
        return
    try:
        with tarfile.open(archivo) as comprimido:
            comprimido.extractall(raiz, filter="data")
    except tarfile.TarError as fallo:
        raise FalloDelMotorDiario(f"«{archivo.name}» no se puede descomprimir sin riesgo: {fallo}") from fallo


def buscar_binario(carpeta, nombre):
    """El primer fichero llamado `nombre` dentro de `carpeta`, a cualquier profundidad."""
    for ruta in sorted(carpeta.rglob(nombre)):
        if ruta.is_file():
            return ruta
    raise FalloDelMotorDiario(f"el paquete no trae «{nombre}»")


def ejecutar(orden, tiempo_maximo):
    """Lanza `orden` sin shell y devuelve su código y su salida (la normal y la de error)."""
    try:
        hecho = subprocess.run(orden, capture_output=True, text=True, encoding="utf-8",
                               errors="replace", timeout=tiempo_maximo, check=False)
    except subprocess.TimeoutExpired as fallo:
        raise FalloDelMotorDiario(f"«{orden[0]}» no terminó en {tiempo_maximo} s") from fallo
    return hecho.returncode, hecho.stdout + hecho.stderr


def escribir_salida_del_flujo(valores):
    """Deja `valores` como salidas del paso (GITHUB_OUTPUT) y los cuenta en el registro."""
    for clave, valor in valores.items():
        print(f"{clave}={valor}")
    ruta = os.environ.get("GITHUB_OUTPUT")
    if ruta:
        with open(ruta, "a", encoding="utf-8") as salida:
            for clave, valor in valores.items():
                salida.write(f"{clave}={valor}\n")


def gh(*argumentos):
    """Una orden de `gh` sobre el repositorio del flujo; falla si sale con error."""
    codigo, salida = ejecutar(["gh", *argumentos], TIEMPO_DE_ESPERA_DE_LA_RED)
    if codigo != 0:
        raise FalloDelMotorDiario(f"gh {argumentos[0]} {argumentos[1]} falló: {salida}")
    return salida


def git(*argumentos):
    codigo, salida = ejecutar(["git", *argumentos], TIEMPO_DE_ESPERA_DE_LA_RED)
    if codigo != 0:
        raise FalloDelMotorDiario(f"git {argumentos[0]} falló: {salida}")
    return salida


def abiertos(tipo):
    """Los avisos (`issue`) o las peticiones (`pr`) abiertos del repositorio, con número y título."""
    return json.loads(gh(tipo, "list", "--state", "open", "--limit", str(ABIERTOS_QUE_SE_MIRAN),
                         "--json", "number,title"))


# ------------------------------------------------------------------------------------------------
# Las tres órdenes
# ------------------------------------------------------------------------------------------------


def consultar(argumentos):
    """¿Hay que comprobar? La compilación pedida a mano, o la de la última estable."""
    a_mano = bool(argumentos.compilacion)
    if a_mano:
        compilacion = compilacion_de_la_estable(argumentos.compilacion)
        estable = "pedida a mano"
    else:
        publicacion = leer_api(f"/repos/{REPOSITORIO_DE_LLAMA}/releases/latest")
        estable = publicacion["tag_name"]
        fichero = paquete_de(publicacion, FICHERO_DE_LA_COMPILACION)
        texto = leer_texto(fichero.direccion, BYTES_MAXIMOS_DEL_FICHERO_DE_LA_COMPILACION)
        datos = texto.encode("utf-8")
        comprobar_descarga(fichero, hashlib.sha256(datos).hexdigest(), len(datos))
        compilacion = compilacion_de_la_estable(texto)
    versiones = versiones_de_la_lista(Path(LISTA_DE_COMPATIBLES).read_text(encoding="utf-8"))
    titulos = [abierto["title"] for abierto in abiertos("issue")]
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
    binario = buscar_binario(carpeta / "motor", BINARIO_DEL_MOTOR[sistema])
    binario.chmod(binario.stat().st_mode | 0o755)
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


def nueva_lista(programator, compilacion, publicacion, carpeta):
    """Saca las listas de las fuentes, compone la lista con la entrada nueva, la deja en el
    repositorio y comprueba que Programator la lee. Devuelve su texto."""
    fuentes = carpeta / "fuentes"
    for fuente in FUENTES_DE_LAS_LISTAS:
        texto = leer_texto(FUENTES_EN_GITHUB.format(repositorio=REPOSITORIO_DE_LLAMA,
                                                     compilacion=compilacion, fuente=fuente))
        (fuentes / fuente).parent.mkdir(parents=True, exist_ok=True)
        (fuentes / fuente).write_text(texto, encoding="utf-8", newline="")
    codigo, listas = ejecutar([str(programator), "--listas-del-motor", str(fuentes)], TIEMPO_DE_ESPERA_DE_LA_RED)
    if codigo != 0:
        raise FalloDelMotorDiario(listas)
    entrada = entrada_de_la_compilacion(
        compilacion,
        fecha_de_publicacion(publicacion),
        version_de_programator(Path(CARGO_TOML).read_text(encoding="utf-8")),
        listas,
        paquetes_de_la_entrada(publicacion, compilacion),
    )
    lista = Path(LISTA_DE_COMPATIBLES)
    texto = lista_con_la_entrada(lista.read_text(encoding="utf-8"), entrada)
    lista.write_text(texto, encoding="utf-8", newline="")
    # Las pruebas del módulo leen la lista incluida en la compilación: si la entrada no vale, fallan.
    codigo, salida = ejecutar(["cargo", "test", "--locked", "--lib", "motor::compilacion"],
                              TIEMPO_MAXIMO_DE_LA_COMPILACION)
    if codigo != 0:
        raise FalloDelMotorDiario(salida)
    return texto


def comprobar(argumentos):
    """El trabajo de un sistema. Deja siempre su resultado; sale con 1 si no llega al final."""
    sistema = argumentos.sistema
    compilacion = compilacion_de_la_estable(argumentos.compilacion)
    carpeta = Path(argumentos.carpeta)
    resultado = {"sistema": sistema, "compilacion": compilacion, "etapa": ETAPA_PREPARAR,
                 "codigo": None, "salida": ""}
    try:
        binario, modelo, publicacion = preparar(sistema, compilacion, carpeta)
        resultado["etapa"] = ETAPA_COMPILAR
        compilar()
        resultado["etapa"] = ETAPA_COMPROBAR
        programator = Path(PROGRAMATOR_COMPILADO[sistema])
        codigo, salida = ejecutar([str(programator), "--comprobar-motor", str(binario), str(modelo)],
                                  TIEMPO_MAXIMO_DE_LA_COMPROBACION)
        resultado["codigo"], resultado["salida"] = codigo, salida
        if codigo == 0 and argumentos.entrada:
            resultado["etapa"] = ETAPA_LISTAS
            texto = nueva_lista(programator, compilacion, publicacion, carpeta)
            Path(argumentos.entrada).write_text(texto, encoding="utf-8", newline="")
        if codigo == 0:
            resultado["etapa"] = ETAPA_HECHO
    except (FalloDelMotorDiario, OSError, KeyError, ValueError) as fallo:
        resultado["salida"] = f"{resultado['salida']}\n{type(fallo).__name__}: {fallo}".strip()
    Path(argumentos.resultado).write_text(json.dumps(resultado, ensure_ascii=False, indent=2),
                                          encoding="utf-8")
    print(resultado["salida"])
    print(f"etapa: {resultado['etapa']}, código: {resultado['codigo']}")
    return 0 if resultado["etapa"] == ETAPA_HECHO else 1


def informar(argumentos):
    """Abre o pone al día la petición de cambio, si todo pasa, o el aviso, si algo falla."""
    compilacion = compilacion_de_la_estable(argumentos.compilacion)
    carpeta = Path(argumentos.resultados)
    # Si ningún sistema llegó a guardar su resultado, la carpeta ni existe: es un aviso igual.
    carpeta.mkdir(parents=True, exist_ok=True)
    resultados = [json.loads(ruta.read_text(encoding="utf-8"))
                  for ruta in sorted(carpeta.rglob("resultado-*.json"))]
    entradas = sorted(carpeta.rglob(Path(LISTA_DE_COMPATIBLES).name))
    ejecucion = (f"{os.environ.get('GITHUB_SERVER_URL', '')}/{os.environ.get('GITHUB_REPOSITORY', '')}"
                 f"/actions/runs/{os.environ.get('GITHUB_RUN_ID', '')}")
    cuerpo = carpeta / "cuerpo.md"
    if todo_bien(resultados) and entradas:
        cuerpo.write_text(cuerpo_de_la_peticion(compilacion, argumentos.estable, resultados, ejecucion),
                          encoding="utf-8")
        abrir_la_peticion(compilacion, entradas[0], cuerpo)
        return 0
    cuerpo.write_text(cuerpo_del_aviso(compilacion, argumentos.estable, resultados, ejecucion),
                      encoding="utf-8")
    abrir_el_aviso(compilacion, cuerpo)
    return 0


def abrir_la_peticion(compilacion, lista_nueva, cuerpo):
    """Sube la lista nueva a su rama y abre la petición, o pone al día la que ya está abierta."""
    rama = RAMA_DE_LA_PETICION.format(compilacion=compilacion)
    titulo = TITULO_DE_LA_PETICION.format(compilacion=compilacion)
    git("switch", "-C", rama)
    shutil.copyfile(lista_nueva, LISTA_DE_COMPATIBLES)
    git("add", LISTA_DE_COMPATIBLES)
    git("-c", f"user.name={AUTOR_DEL_COMMIT}", "-c", f"user.email={CORREO_DEL_AUTOR}",
        "commit", "-m", f"motor: {titulo}")
    git("push", "--force", "origin", f"HEAD:refs/heads/{rama}")
    numero = numero_del_abierto(abiertos("pr"), titulo)
    if numero is None:
        gh("pr", "create", "--head", rama, "--title", titulo, "--body-file", str(cuerpo))
    else:
        gh("pr", "edit", str(numero), "--body-file", str(cuerpo))


def abrir_el_aviso(compilacion, cuerpo):
    """Abre el aviso de la compilación, o pone al día el que ya está abierto."""
    titulo = TITULO_DEL_AVISO.format(compilacion=compilacion)
    numero = numero_del_abierto(abiertos("issue"), titulo)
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
        print(f"motor-diario: {fallo}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
