"""Pruebas de la lógica que decide de la comprobación diaria del motor (motor_diario.py).

Prueban sobre todo funciones puras; la orden `comprobar` se prueba con la red, la compilación y
Programator sustituidos. No tocan la red, ni GitHub, ni el disco fuera de una carpeta temporal
propia. Se lanzan desde la raíz del repositorio con:

    python3 -m unittest discover -s herramientas/motor-diario -p "prueba_*.py"
"""

import argparse
import errno
import gzip
import hashlib
import http.client
import io
import json
import os
import shutil
import sys
import tarfile
import tempfile
import time
import unittest
import urllib.error
import zipfile
import zlib
from pathlib import Path
from unittest import mock

import motor_diario as md

HUELLA = "894a5a682bf6dd95782b2f3225da8eb042ec99dc1d934b0d6d8ac1088a2b9ef9"

# Lo que devuelve la API de GitHub para la publicación b12977 (recortado a dos ficheros):
# https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/b12977
PUBLICACION_B12977 = {
    "tag_name": "b12977",
    "published_at": "2026-12-04T07:46:23Z",
    "assets": [
        {
            "name": "llama-b12977-bin-ubuntu-cuda-12.8-x64.tar.gz",
            "size": 229754183,
            "digest": "sha256:" + HUELLA,
            "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/"
            "b12977/llama-b12977-bin-ubuntu-cuda-12.8-x64.tar.gz",
        },
        {
            "name": "llama-b12977-bin-win-cpu-x64.zip",
            "size": 25598865,
            "digest": None,
            "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/"
            "b12977/llama-b12977-bin-win-cpu-x64.zip",
        },
    ],
}

LISTA = """fabrica = "b10993"

[[compilacion]]
version = "b10993"
fecha = "2026-09-16"
programator = "1.5.0"
arquitecturas = [
    "llama",
]
pre_tokenizadores = [
    "qwen2",
]

[[compilacion.paquete]]
variante = "linux-cuda-12.8-x64"
nombre = "llama-b10993-bin-ubuntu-cuda-12.8-x64.tar.gz"
sha256 = "4c31cc63e8a9436a113875e538bc59685ad927f44ee8d992b26789730ecb8f98"
bytes = 168895037
"""


def resultado(sistema, etapa="hecho", codigo=0, salida="tabla", fallo=None):
    return {"sistema": sistema, "etapa": etapa, "codigo": codigo, "salida": salida, "fallo": fallo}


class CompilacionDeLaEstable(unittest.TestCase):
    def test_lee_la_compilacion_del_fichero(self):
        self.assertEqual(md.compilacion_de_la_estable("b12977\n"), "b12977")

    def test_rechaza_lo_que_no_es_una_compilacion(self):
        for texto in ["", "v1.1.1", "b12a77", "b12977 b12978", "12977"]:
            with self.subTest(texto=texto), self.assertRaises(md.FalloDelMotorDiario):
                md.compilacion_de_la_estable(texto)


class Huellas(unittest.TestCase):
    def test_la_huella_sale_del_digest(self):
        self.assertEqual(md.huella_del_digest("sha256:" + HUELLA.upper()), HUELLA)

    def test_una_huella_con_forma_inesperada_es_ajena_con_o_sin_su_algoritmo(self):
        for digest in [None, "", 7, ["sha256:" + HUELLA], "md5:abc", HUELLA, "sha256:", "sha256:corta",
                       "sha256:" + "z" * 64]:
            with self.subTest(digest=digest):
                with self.assertRaises(md.FalloAjeno) as fallo:
                    md.huella_del_digest(digest)
                self.assertIn(str(digest), str(fallo.exception))

    def test_sin_digest_o_con_otro_algoritmo_no_hay_huella(self):
        for digest in [None, "", "md5:abc", "sha256:corta", "sha256:" + "z" * 64]:
            with self.subTest(digest=digest), self.assertRaises(md.FalloDelMotorDiario):
                md.huella_del_digest(digest)

    def test_una_huella_de_otro_largo_no_vale_aunque_sea_hexadecimal(self):
        for huella in [HUELLA[:-1], HUELLA + "0"]:
            with self.subTest(cifras=len(huella)), self.assertRaises(md.FalloDelMotorDiario):
                md.huella_del_digest("sha256:" + huella)

    def test_otro_algoritmo_no_vale_aunque_traiga_64_cifras(self):
        # «sha512:» tiene el mismo largo que «sha256:»: sin mirar el algoritmo, lo que sigue
        # pasaría por una huella SHA-256.
        with self.assertRaises(md.FalloDelMotorDiario):
            md.huella_del_digest("sha512:" + HUELLA)

    def test_una_descarga_con_otra_huella_o_tamano_se_rechaza(self):
        paquete = md.Paquete("a.zip", "https://x/a.zip", HUELLA, 10)
        md.comprobar_descarga(paquete, HUELLA, 10)
        with self.assertRaises(md.FalloDelMotorDiario):
            md.comprobar_descarga(paquete, "0" * 64, 10)
        with self.assertRaises(md.FalloDelMotorDiario):
            md.comprobar_descarga(paquete, HUELLA, 11)


class Paquetes(unittest.TestCase):
    def test_el_paquete_trae_su_direccion_huella_y_tamano(self):
        paquete = md.paquete_de(PUBLICACION_B12977, "llama-b12977-bin-ubuntu-cuda-12.8-x64.tar.gz")
        self.assertEqual(paquete.sha256, HUELLA)
        self.assertEqual(paquete.bytes, 229754183)
        self.assertTrue(paquete.direccion.endswith("/b12977/" + paquete.nombre))

    def test_un_paquete_que_falta_o_sin_huella_se_rechaza(self):
        for nombre in ["no-esta.zip", "llama-b12977-bin-win-cpu-x64.zip"]:
            with self.subTest(nombre=nombre), self.assertRaises(md.FalloDelMotorDiario):
                md.paquete_de(PUBLICACION_B12977, nombre)

    def test_los_nombres_de_cpu_son_los_de_la_publicacion(self):
        self.assertEqual(
            md.nombre_del_paquete(md.PAQUETES_DE_CPU["linux"], "b12977"),
            "llama-b12977-bin-ubuntu-x64.tar.gz",
        )
        self.assertEqual(
            md.nombre_del_paquete(md.PAQUETES_DE_CPU["windows"], "b12977"),
            "llama-b12977-bin-win-cpu-x64.zip",
        )


class Decision(unittest.TestCase):
    def test_las_versiones_salen_de_la_lista(self):
        self.assertEqual(md.versiones_de_la_lista(LISTA), {"b10993"})

    def test_una_compilacion_nueva_se_comprueba(self):
        comprobar, _ = md.hay_que_comprobar("b12977", {"b10993"}, [], a_mano=False)
        self.assertTrue(comprobar)

    def test_una_compilacion_de_la_lista_no_se_vuelve_a_comprobar(self):
        comprobar, motivo = md.hay_que_comprobar("b10993", {"b10993"}, [], a_mano=False)
        self.assertFalse(comprobar)
        self.assertIn("b10993", motivo)

    def test_con_su_aviso_abierto_no_se_vuelve_a_comprobar(self):
        abiertos = [md.TITULO_DEL_AVISO.format(compilacion="b12977")]
        comprobar, _ = md.hay_que_comprobar("b12977", {"b10993"}, abiertos, a_mano=False)
        self.assertFalse(comprobar)

    def test_el_aviso_de_otra_compilacion_no_cuenta(self):
        abiertos = [md.TITULO_DEL_AVISO.format(compilacion="b12900")]
        comprobar, _ = md.hay_que_comprobar("b12977", {"b10993"}, abiertos, a_mano=False)
        self.assertTrue(comprobar)

    def test_a_mano_se_comprueba_aunque_tenga_su_aviso_abierto(self):
        abiertos = [md.TITULO_DEL_AVISO.format(compilacion="b12977")]
        comprobar, _ = md.hay_que_comprobar("b12977", {"b10993"}, abiertos, a_mano=True)
        self.assertTrue(comprobar)

    def test_a_mano_tampoco_se_comprueba_la_que_ya_esta_en_la_lista(self):
        # Su entrada saldría repetida y Programator rechazaría la lista: un aviso falso de rotura.
        versiones = md.versiones_de_la_lista(LISTA_DE_DOS)
        abiertos = [md.TITULO_DEL_AVISO.format(compilacion="b12977")]
        for titulos in [[], abiertos]:
            with self.subTest(titulos=titulos):
                self.assertEqual(md.hay_que_comprobar("b12977", versiones, titulos, a_mano=True),
                                 (False, md.texto_ya_en_la_lista("b12977")))

    def test_el_abierto_se_busca_por_su_titulo_exacto(self):
        abiertos = [
            {"number": 4, "title": "llama.cpp b12977 rompe Programator (otro)"},
            {"number": 7, "title": "llama.cpp b12977 rompe Programator"},
        ]
        titulo = md.TITULO_DEL_AVISO.format(compilacion="b12977")
        self.assertEqual(md.numero_del_abierto(abiertos, titulo), 7)
        self.assertIsNone(md.numero_del_abierto(abiertos[:1], titulo))


class Descompresion(unittest.TestCase):
    def test_un_zip_con_rutas_que_salen_de_la_carpeta_no_se_descomprime(self):
        with tempfile.TemporaryDirectory() as carpeta:
            zip_malo = Path(carpeta) / "malo.zip"
            with zipfile.ZipFile(zip_malo, "w") as z:
                z.writestr("../fuera.txt", "x")
            with self.assertRaises(md.FalloDelMotorDiario):
                md.descomprimir(zip_malo, Path(carpeta) / "dentro")
            self.assertFalse((Path(carpeta) / "fuera.txt").exists())

    def test_un_tar_con_rutas_que_salen_de_la_carpeta_no_se_descomprime(self):
        with tempfile.TemporaryDirectory() as carpeta:
            tar_malo = Path(carpeta) / "malo.tar.gz"
            with tarfile.open(tar_malo, "w:gz") as t:
                datos = b"x"
                info = tarfile.TarInfo("../fuera.txt")
                info.size = len(datos)
                t.addfile(info, io.BytesIO(datos))
            with self.assertRaises(md.FalloDelMotorDiario):
                md.descomprimir(tar_malo, Path(carpeta) / "dentro")
            self.assertFalse((Path(carpeta) / "fuera.txt").exists())

    def test_el_binario_se_encuentra_en_cualquier_subcarpeta(self):
        with tempfile.TemporaryDirectory() as carpeta:
            zip_bueno = Path(carpeta) / "bueno.zip"
            with zipfile.ZipFile(zip_bueno, "w") as z:
                z.writestr("build/bin/llama-server", "x")
            destino = Path(carpeta) / "dentro"
            md.descomprimir(zip_bueno, destino)
            encontrado = md.buscar_binario(destino, "llama-server")
            self.assertEqual(encontrado, destino / "build" / "bin" / "llama-server")
            with self.assertRaises(md.FalloDelMotorDiario):
                md.buscar_binario(destino, "llama-server.exe")


def zip_de_prueba(datos=b"x" * 5000, metodo=zipfile.ZIP_STORED):
    """Un zip bueno, sin comprimir si no se pide otro método, con el motor dentro."""
    memoria = io.BytesIO()
    with zipfile.ZipFile(memoria, "w", metodo) as z:
        z.writestr("llama-server", datos)
    return memoria.getvalue()


def tar_de_prueba():
    """Un tar bueno, sin comprimir, con un motor dentro que no se deja comprimir mucho."""
    memoria, datos = io.BytesIO(), os.urandom(200_000)
    with tarfile.open(fileobj=memoria, mode="w") as t:
        info = tarfile.TarInfo("llama-server")
        info.size = len(datos)
        t.addfile(info, io.BytesIO(datos))
    return memoria.getvalue()


def gzip_con_el_flujo_roto(datos):
    """Un gzip con `datos` y, detrás, bloques del tipo 3, que no existe (RFC 1951, 3.2.3)."""
    compresor = zlib.compressobj(wbits=zlib.MAX_WBITS | 16)
    return compresor.compress(datos) + compresor.flush(zlib.Z_FULL_FLUSH) + b"\x07" * 2000


def zip_con_los_datos_rotos(metodo):
    """Un zip comprimido con `metodo` y con 0xFF en lugar de sus datos, que empiezan tras la cabecera
    de 30 bytes, el nombre y, con LZMA, los 9 bytes de sus propiedades."""
    roto = bytearray(zip_de_prueba(metodo=metodo))
    datos = 30 + len("llama-server") + (9 if metodo == zipfile.ZIP_LZMA else 0)
    roto[datos:datos + 8] = b"\xff" * 8
    return bytes(roto)


def paquetes_rotos():
    """Los contenidos que no se pueden descomprimir, con el nombre del paquete de cada uno."""
    zip_bueno, tar = zip_de_prueba(), tar_de_prueba()
    tar_bueno = gzip.compress(tar)
    cifrado = bytearray(zip_bueno)
    # El bit 0 de las marcas de la entrada, en su cabecera y en el directorio: «cifrado».
    cifrado[6] |= 1
    cifrado[zip_bueno.index(b"PK\x01\x02") + 8] |= 1
    return {
        "p.zip que no es un zip": b"esto no es nada",
        "p.zip vacío": b"",
        "p.zip cortado": zip_bueno[:len(zip_bueno) // 2],
        "p.zip sin un byte de en medio": zip_bueno[:2000] + zip_bueno[2001:],
        "p.zip sin su primera mitad": zip_bueno[len(zip_bueno) // 2:],
        "p.zip con LZMA roto": zip_con_los_datos_rotos(zipfile.ZIP_LZMA),
        "p.zip con bzip2 roto": zip_con_los_datos_rotos(zipfile.ZIP_BZIP2),
        "p.zip con otros datos": zip_bueno.replace(b"xxxx", b"xxyx", 1),
        "p.zip cifrado": bytes(cifrado),
        "p.tar.gz que no es un tar": b"esto no es nada",
        "p.tar.gz vacío": b"",
        "p.tar.gz con un gzip que no lleva un tar": gzip.compress(b"esto no es un tar"),
        "p.tar.gz cortado": tar_bueno[:len(tar_bueno) // 2],
        "p.tar.gz cortado al empezar": tar_bueno[:30],
        "p.tar.gz con el flujo roto": gzip_con_el_flujo_roto(tar[:len(tar) // 2]),
        "p.tar.gz con el flujo roto al empezar": gzip_con_el_flujo_roto(b""),
    }


class PaqueteRoto(unittest.TestCase):
    """Un paquete con la huella publicada que no se descomprime: lo publicado está roto."""

    def descomprimir(self, nombre, datos):
        with tempfile.TemporaryDirectory() as carpeta:
            archivo = Path(carpeta) / nombre
            archivo.write_bytes(datos)
            md.descomprimir(archivo, Path(carpeta) / "dentro")

    def test_los_buenos_de_estas_pruebas_se_descomprimen(self):
        self.descomprimir("p.zip", zip_de_prueba())
        self.descomprimir("p.tar.gz", gzip.compress(tar_de_prueba()))

    def test_cualquiera_acusa_a_la_compilacion_y_nombra_el_paquete(self):
        for caso, datos in paquetes_rotos().items():
            with self.subTest(caso=caso):
                nombre = caso.split()[0]
                with self.assertRaises(md.FalloDelMotorDiario) as fallo:
                    self.descomprimir(nombre, datos)
                self.assertEqual(md.de_que_es_el_fallo(md.ETAPA_PREPARAR, fallo.exception),
                                 md.FALLO_DEL_MOTOR)
                self.assertIn(f"«{nombre}»", str(fallo.exception))
                self.assertIn(type(fallo.exception.__cause__).__name__, str(fallo.exception))

    def test_un_gzip_que_no_casa_con_su_suma_acusa_a_la_compilacion_aunque_sea_un_oserror(self):
        roto = gzip.BadGzipFile("CRC check failed")
        self.assertIsInstance(roto, OSError)
        with mock.patch.object(tarfile.TarFile, "extractall", side_effect=roto), \
                self.assertRaises(md.FalloDelMotorDiario) as fallo:
            self.descomprimir("p.tar.gz", gzip.compress(tar_de_prueba()))
        self.assertIn("CRC check failed", str(fallo.exception))

    def test_un_fallo_del_sistema_al_descomprimir_es_ajeno_y_se_cuenta(self):
        del_sistema = [OSError(numero, "x") for numero in [
            errno.ENOSPC, errno.EDQUOT, errno.EFBIG, errno.EACCES, errno.EPERM, errno.EROFS, errno.EIO,
            errno.EMFILE, errno.ENFILE, errno.ENOMEM]] + [MemoryError()]
        for nombre, datos, clase in [("p.zip", zip_de_prueba(), zipfile.ZipFile),
                                     ("p.tar.gz", gzip.compress(tar_de_prueba()), tarfile.TarFile)]:
            for causa in del_sistema:
                with self.subTest(nombre=nombre, causa=repr(causa)), \
                        mock.patch.object(clase, "extractall", side_effect=causa):
                    with self.assertRaises(type(causa)) as fallo:
                        self.descomprimir(nombre, datos)
                    self.assertIs(fallo.exception, causa)
                    self.assertIsInstance(causa, md.FALLOS_QUE_SE_CUENTAN)
                    self.assertEqual(md.de_que_es_el_fallo(md.ETAPA_PREPARAR, causa), md.FALLO_AJENO)


class Entrada(unittest.TestCase):
    LISTAS = 'arquitecturas = [\n    "llama",\n]\npre_tokenizadores = [\n    "qwen4",\n]\n'

    def test_la_version_de_programator_sale_de_cargo_toml(self):
        cargo = '[package]\nname = "programator"\nversion = "1.6.0"\n\n[dependencies]\n'
        self.assertEqual(md.version_de_programator(cargo), "1.6.0")

    def test_la_fecha_es_el_dia_de_publicacion(self):
        self.assertEqual(md.fecha_de_publicacion(PUBLICACION_B12977), "2026-12-04")

    def test_la_entrada_tiene_la_forma_de_la_lista(self):
        paquetes = [
            ("linux-cuda-12.8-x64", md.Paquete("p.tar.gz", "https://x/p.tar.gz", HUELLA, 9)),
        ]
        self.assertEqual(
            md.entrada_de_la_compilacion("b12977", "2026-12-04", "1.6.0", self.LISTAS, paquetes),
            '[[compilacion]]\nversion = "b12977"\nfecha = "2026-12-04"\nprogramator = "1.6.0"\n'
            + self.LISTAS
            + '\n[[compilacion.paquete]]\nvariante = "linux-cuda-12.8-x64"\n'
            'nombre = "p.tar.gz"\nsha256 = "' + HUELLA + '"\nbytes = 9\n',
        )

    def test_la_entrada_va_al_final_de_la_lista_tras_una_linea_en_blanco(self):
        nueva = md.lista_con_la_entrada(LISTA, "[[compilacion]]\n")
        self.assertTrue(nueva.startswith(LISTA))
        self.assertTrue(nueva.endswith("bytes = 168895037\n\n[[compilacion]]\n"))
        self.assertEqual(md.versiones_de_la_lista(nueva + 'version = "b12977"\n'
                                                  'fecha = "x"\n'), {"b10993", "b12977"})

    def test_los_paquetes_de_la_entrada_son_los_de_las_variantes_de_los_guiones(self):
        publicacion = {
            "assets": [
                {
                    "name": md.nombre_del_paquete(plantilla, "b12977"),
                    "size": 1,
                    "digest": "sha256:" + HUELLA,
                    "browser_download_url": "https://x",
                }
                for _, plantilla in md.PAQUETES_DE_LA_ENTRADA
            ]
        }
        paquetes = md.paquetes_de_la_entrada(publicacion, "b12977")
        self.assertEqual(
            [(variante, p.nombre) for variante, p in paquetes],
            [
                ("windows-cuda-12.4-x64", "llama-b12977-bin-win-cuda-12.4-x64.zip"),
                ("windows-cuda-12.4-x64", "cudart-llama-bin-win-cuda-12.4-x64.zip"),
                ("linux-cuda-12.8-x64", "llama-b12977-bin-ubuntu-cuda-12.8-x64.tar.gz"),
                ("linux-cuda-12.8-x64", "cudart-llama-b12977-bin-ubuntu-cuda-12.8-x64.tar.gz"),
            ],
        )


class Informe(unittest.TestCase):
    def test_solo_hay_peticion_con_los_dos_sistemas_hechos_y_en_cero(self):
        bien = [resultado("linux"), resultado("windows")]
        self.assertEqual(md.que_se_abre(bien, True), md.ABRIR_LA_PETICION)
        for resultados in [bien[:1], [resultado("linux"), resultado("windows", codigo=1)],
                           [resultado("linux"), resultado("windows", etapa="preparar")]]:
            with self.subTest(resultados=resultados):
                self.assertNotEqual(md.que_se_abre(resultados, True), md.ABRIR_LA_PETICION)

    def test_el_aviso_cuenta_cada_sistema_y_el_que_falta(self):
        cuerpo = md.cuerpo_del_aviso(
            "b12977",
            "v1.1.1",
            [resultado("linux", codigo=1, salida="opciones  falla: OpcionRechazada")],
            "https://github.com/o/r/actions/runs/1",
        )
        self.assertIn("b12977", cuerpo)
        self.assertIn("v1.1.1", cuerpo)
        self.assertIn("falla: OpcionRechazada", cuerpo)
        self.assertIn("windows", cuerpo)
        self.assertIn(md.SIN_RESULTADO, cuerpo)
        self.assertIn("https://github.com/o/r/actions/runs/1", cuerpo)

    def test_la_salida_larga_se_recorta_por_el_final(self):
        salida = "\n".join(f"linea {n}" for n in range(md.LINEAS_MAXIMAS_DE_LA_SALIDA + 50))
        cuerpo = md.cuerpo_del_aviso("b1", "v1", [resultado("linux", salida=salida)], "u")
        self.assertNotIn("linea 0\n", cuerpo)
        self.assertIn(f"linea {md.LINEAS_MAXIMAS_DE_LA_SALIDA + 49}", cuerpo)

    def test_unas_comillas_de_bloque_en_la_salida_no_cierran_el_bloque(self):
        salida = "antes\n```\nmarkdown que no debe salir del bloque\n```"
        cuerpo = md.cuerpo_del_aviso("b1", "v1", [resultado("linux", salida=salida)], "u")
        self.assertEqual(cuerpo.count("```"), 2, cuerpo)
        self.assertIn("'''\nmarkdown que no debe salir del bloque\n'''", cuerpo)

    def test_la_peticion_cuenta_la_estable_y_las_tablas(self):
        cuerpo = md.cuerpo_de_la_peticion(
            "b12977",
            "v1.1.1",
            [resultado("linux", salida="tabla linux"), resultado("windows", salida="tabla win")],
            "https://github.com/o/r/actions/runs/1",
        )
        for texto in ["b12977", "v1.1.1", "tabla linux", "tabla win", md.LISTA_DE_COMPATIBLES]:
            self.assertIn(texto, cuerpo)


def listas_en_toml(arquitecturas, pre_tokenizadores):
    """Las dos listas como las escribe `programator --listas-del-motor`."""

    def lista(clave, nombres):
        return f"{clave} = [\n" + "".join(f'    "{nombre}",\n' for nombre in nombres) + "]\n"

    return lista("arquitecturas", arquitecturas) + lista("pre_tokenizadores", pre_tokenizadores)


# La lista de compatibles con dos entradas: la b10993, con nombres que ya no se usan, y la b12977,
# la última, con 20 arquitecturas y 10 pre-tokenizadores. El 10 % es 2 y 1 nombres.
ARQUITECTURAS_B12977 = [f"arq{n}" for n in range(20)]
PRE_TOKENIZADORES_B12977 = [f"pre{n}" for n in range(10)]


def entrada_de_prueba(version, arquitecturas, pre_tokenizadores):
    return (
        f'[[compilacion]]\nversion = "{version}"\nfecha = "2026-12-04"\nprogramator = "1.6.0"\n'
        + listas_en_toml(arquitecturas, pre_tokenizadores)
        + '\n[[compilacion.paquete]]\nvariante = "linux-cuda-12.8-x64"\nnombre = "p.tar.gz"\n'
        f'sha256 = "{HUELLA}"\nbytes = 9\n'
    )


LISTA_DE_DOS = (
    'fabrica = "b12977"\n\n'
    + entrada_de_prueba("b10993", ["vieja"], ["viejo"])
    + "\n"
    + entrada_de_prueba("b12977", ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977)
)


def sin(nombres, *quitados):
    return [nombre for nombre in nombres if nombre not in quitados]


class RevisionDeLasListas(unittest.TestCase):
    """El guion revisa lo que sale de las fuentes antes de componer la entrada."""

    def test_una_lista_vacia_detiene_el_guion_y_la_nombra(self):
        for clave, listas in [
            ("arquitecturas", listas_en_toml([], PRE_TOKENIZADORES_B12977)),
            ("pre_tokenizadores", listas_en_toml(ARQUITECTURAS_B12977, [])),
        ]:
            # También sin entradas con que comparar: la parada no depende del umbral.
            for lista in [LISTA_DE_DOS, 'fabrica = "b1"\n']:
                with self.subTest(clave=clave, lista=lista[:20]):
                    with self.assertRaises(md.FalloDelMotorDiario) as fallo:
                        md.revisar_listas(listas, lista)
                    self.assertIn(clave, str(fallo.exception))
                    self.assertIn("vacía", str(fallo.exception))

    def test_sin_entradas_con_que_comparar_no_falta_nada(self):
        listas = listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977)
        self.assertEqual(md.revisar_listas(listas, 'fabrica = "b1"\n'),
                         {"anterior": None, "arquitecturas": [], "pre_tokenizadores": []})

    def test_una_lista_que_no_sale_detiene_el_guion_y_la_nombra(self):
        solo_arquitecturas = 'arquitecturas = [\n    "arq0",\n]\n'
        with self.assertRaises(md.FalloDelMotorDiario) as fallo:
            md.revisar_listas(solo_arquitecturas, LISTA_DE_DOS)
        self.assertIn("pre_tokenizadores", str(fallo.exception))

    def test_con_las_mismas_listas_no_falta_nada(self):
        listas = listas_en_toml(ARQUITECTURAS_B12977 + ["nueva"], PRE_TOKENIZADORES_B12977)
        faltan = md.revisar_listas(listas, LISTA_DE_DOS)
        self.assertEqual(faltan, {"anterior": "b12977", "arquitecturas": [],
                                  "pre_tokenizadores": []})

    def test_se_compara_con_la_ultima_entrada_y_no_con_las_anteriores(self):
        # «vieja» y «viejo» solo están en la b10993: que no salgan no es que falten.
        listas = listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977)
        faltan = md.revisar_listas(listas, LISTA_DE_DOS)
        self.assertEqual(faltan["anterior"], "b12977")
        self.assertNotIn("vieja", faltan["arquitecturas"])

    def test_la_ultima_es_la_de_numero_mas_alto(self):
        # «b9999» va detrás en el fichero, pero es más vieja que «b12977»: como texto saldría más
        # nueva.
        lista = LISTA_DE_DOS + "\n" + entrada_de_prueba("b9999", ["vieja"], ["viejo"])
        listas = listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977)
        self.assertEqual(md.revisar_listas(listas, lista)["anterior"], "b12977")

    def test_hasta_el_umbral_sigue_y_nombra_los_que_faltan(self):
        listas = listas_en_toml(sin(ARQUITECTURAS_B12977, "arq3", "arq7"),
                                sin(PRE_TOKENIZADORES_B12977, "pre1"))
        faltan = md.revisar_listas(listas, LISTA_DE_DOS)
        self.assertEqual(faltan, {"anterior": "b12977", "arquitecturas": ["arq3", "arq7"],
                                  "pre_tokenizadores": ["pre1"]})

    def test_por_encima_del_umbral_la_extraccion_se_da_por_rota(self):
        for clave, listas in [
            ("arquitecturas", listas_en_toml(sin(ARQUITECTURAS_B12977, "arq1", "arq2", "arq3"),
                                             PRE_TOKENIZADORES_B12977)),
            ("pre_tokenizadores", listas_en_toml(ARQUITECTURAS_B12977,
                                                 sin(PRE_TOKENIZADORES_B12977, "pre1", "pre2"))),
        ]:
            with self.subTest(clave=clave):
                with self.assertRaises(md.FalloDelMotorDiario) as fallo:
                    md.revisar_listas(listas, LISTA_DE_DOS)
                self.assertIn(clave, str(fallo.exception))
                self.assertIn("b12977", str(fallo.exception))

    def test_el_umbral_es_el_diez_por_ciento(self):
        self.assertEqual(md.PORCENTAJE_MAXIMO_DE_NOMBRES_QUE_FALTAN, 10)

    def test_la_peticion_nombra_los_que_faltan_en_su_apartado(self):
        linux = resultado("linux", salida="tabla linux")
        linux[md.CLAVE_DE_LOS_QUE_FALTAN] = {"anterior": "b12977", "arquitecturas": ["arq3"],
                                              "pre_tokenizadores": ["pre1", "pre2"]}
        cuerpo = md.cuerpo_de_la_peticion("b13368", "v1.2.0", [linux, resultado("windows")], "u")
        self.assertIn(md.APARTADO_DE_LOS_QUE_FALTAN, cuerpo)
        apartado = cuerpo[cuerpo.index(md.APARTADO_DE_LOS_QUE_FALTAN):]
        for texto in ["b12977", "arq3", "pre1", "pre2", "arquitecturas", "pre_tokenizadores"]:
            self.assertIn(texto, apartado)

    def test_sin_nombres_que_falten_la_peticion_no_trae_el_apartado(self):
        linux = resultado("linux")
        linux[md.CLAVE_DE_LOS_QUE_FALTAN] = {"anterior": "b12977", "arquitecturas": [],
                                              "pre_tokenizadores": []}
        for resultados in [[linux, resultado("windows")], [resultado("linux"), resultado("windows")]]:
            cuerpo = md.cuerpo_de_la_peticion("b13368", "v1.2.0", resultados, "u")
            self.assertNotIn(md.APARTADO_DE_LOS_QUE_FALTAN, cuerpo)


class ComprobacionConLasListas(unittest.TestCase):
    """La orden `comprobar` de Linux, con la red, la compilación y Programator sustituidos: lo que
    hace con las listas que salen de las fuentes."""

    def setUp(self):
        carpeta = tempfile.TemporaryDirectory()
        self.addCleanup(carpeta.cleanup)
        self.carpeta = Path(carpeta.name)
        (self.carpeta / "motor").mkdir()
        (self.carpeta / md.LISTA_DE_COMPATIBLES).write_text(LISTA_DE_DOS, encoding="utf-8")
        (self.carpeta / md.CARGO_TOML).write_text('[package]\nversion = "1.6.1"\n', encoding="utf-8")
        anterior = Path.cwd()
        self.addCleanup(os.chdir, anterior)
        os.chdir(self.carpeta)
        publicacion = {
            "published_at": "2026-12-16T00:00:00Z",
            "assets": [
                {"name": md.nombre_del_paquete(plantilla, "b13368"), "size": 1,
                 "digest": "sha256:" + HUELLA, "browser_download_url": "https://x"}
                for _, plantilla in md.PAQUETES_DE_LA_ENTRADA
            ],
        }
        for nombre, sustituto in [
            ("preparar", lambda *_: (Path("llama-server"), Path("m.gguf"), publicacion)),
            ("compilar", lambda: None),
            ("partir", lambda *_: Path("m-00001-of-00002.gguf")),
            ("leer_texto", lambda *_: "fuente"),
        ]:
            parche = mock.patch.object(md, nombre, sustituto)
            parche.start()
            self.addCleanup(parche.stop)

    def comprobar_con(self, listas, pruebas=None):
        """`pruebas` es la salida de `cargo test` cuando falla; sin ella, pasa."""
        self.tiempos = {}

        def ejecutar(orden, tiempo):
            self.tiempos[orden[1]] = tiempo
            if pruebas is not None and orden[:2] == ["cargo", "test"]:
                return 101, pruebas
            return (0, listas) if "--listas-del-motor" in orden else (0, "tabla")

        return self.lanzar_con(ejecutar)

    def lanzar_con(self, ejecutar):
        """El código de `comprobar` y su resultado, con `ejecutar` en lugar de la del guion."""
        with mock.patch.object(md, "ejecutar", ejecutar), \
                mock.patch("sys.stdout", new_callable=io.StringIO):
            codigo = md.comprobar(argparse.Namespace(
                sistema="linux", compilacion="b13368", carpeta=str(self.carpeta / "trabajo"),
                resultado="resultado-linux.json", entrada="entrada.toml"))
        return codigo, json.loads(Path("resultado-linux.json").read_text("utf-8"))

    def test_por_encima_del_umbral_no_hay_entrada_y_sale_el_aviso(self):
        listas = listas_en_toml(sin(ARQUITECTURAS_B12977, "arq1", "arq2", "arq3"),
                                PRE_TOKENIZADORES_B12977)
        codigo, hecho = self.comprobar_con(listas)
        self.assertEqual(codigo, 1)
        self.assertEqual(hecho["etapa"], md.ETAPA_LISTAS)
        self.assertIn("arquitecturas", hecho["salida"])
        self.assertFalse(Path("entrada.toml").exists())
        self.assertEqual(Path(md.LISTA_DE_COMPATIBLES).read_text("utf-8"), LISTA_DE_DOS)
        self.assertEqual(md.que_se_abre([hecho, resultado("windows")], True), md.ABRIR_EL_AVISO)

    def test_con_una_lista_vacia_no_hay_entrada_y_sale_el_aviso(self):
        codigo, hecho = self.comprobar_con(listas_en_toml(ARQUITECTURAS_B12977, []))
        self.assertEqual(codigo, 1)
        self.assertEqual(hecho["etapa"], md.ETAPA_LISTAS)
        self.assertIn("pre_tokenizadores", hecho["salida"])
        self.assertFalse(Path("entrada.toml").exists())

    def test_hasta_el_umbral_hay_entrada_y_el_resultado_nombra_los_que_faltan(self):
        listas = listas_en_toml(sin(ARQUITECTURAS_B12977, "arq3"), PRE_TOKENIZADORES_B12977)
        codigo, hecho = self.comprobar_con(listas)
        self.assertEqual(codigo, 0)
        self.assertEqual(hecho["etapa"], md.ETAPA_HECHO)
        self.assertEqual(hecho[md.CLAVE_DE_LOS_QUE_FALTAN]["arquitecturas"], ["arq3"])
        self.assertIn('version = "b13368"', Path("entrada.toml").read_text("utf-8"))
        cuerpo = md.cuerpo_de_la_peticion("b13368", "v1.2.0", [hecho, resultado("windows")], "u")
        self.assertIn(md.APARTADO_DE_LOS_QUE_FALTAN, cuerpo)

    def test_en_las_listas_solo_acusa_al_motor_lo_que_sale_de_las_fuentes(self):
        listas = listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977)
        vacias = listas_en_toml(ARQUITECTURAS_B12977, [])
        sin_red = "error: failed to download from `https://index.crates.io`"
        for argumentos, esperado in [
            ((vacias,), md.FALLO_DEL_MOTOR),
            ((listas, "error: test failed, to rerun pass `--lib`"), md.FALLO_DEL_MOTOR),
            ((listas, sin_red), md.FALLO_AJENO),
        ]:
            with self.subTest(esperado=esperado):
                Path(md.LISTA_DE_COMPATIBLES).write_text(LISTA_DE_DOS, encoding="utf-8")
                _, hecho = self.comprobar_con(*argumentos)
                self.assertEqual((hecho["etapa"], hecho["fallo"]), (md.ETAPA_LISTAS, esperado))

    def test_una_lista_rechazada_acusa_al_motor_aunque_cargo_escriba_en_color(self):
        # Lo que escribe cargo con CARGO_TERM_COLOR=always, como en el flujo. Aquí `ejecutar` es la
        # de verdad: lanza un programa que escribe eso y sale como cargo.
        en_color = "\x1b[1m\x1b[91merror\x1b[0m: test failed, to rerun pass `--lib`"
        listas = listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977)
        de_verdad = md.ejecutar

        def ejecutar(orden, tiempo):
            if orden[:2] == ["cargo", "test"]:
                programa = f"import sys; sys.stderr.write({en_color!r}); sys.exit(101)"
                return de_verdad([sys.executable, "-c", programa], tiempo)
            return (0, listas) if "--listas-del-motor" in orden else (0, "tabla")

        hecho = self.lanzar_con(ejecutar)[1]
        self.assertEqual((hecho["etapa"], hecho["fallo"]), (md.ETAPA_LISTAS, md.FALLO_DEL_MOTOR))
        self.assertNotIn("\x1b", hecho["salida"])
        self.assertIn("error: test failed, to rerun pass `--lib`", hecho["salida"])

    def test_las_listas_tienen_su_propio_tiempo_maximo(self):
        self.comprobar_con(listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977))
        self.assertEqual(self.tiempos["--listas-del-motor"], md.TIEMPO_MAXIMO_DE_LAS_LISTAS)
        self.assertEqual(self.tiempos["--comprobar-motor"], md.TIEMPO_MAXIMO_DE_LA_COMPROBACION)


class PrimeraParte(unittest.TestCase):
    """Qué fichero de los que deja llama-gguf-split se le da al motor."""

    def test_es_la_que_lleva_el_numero_uno_sin_mirar_el_orden(self):
        self.assertEqual(md.primera_parte(["p-00002-of-00002.gguf", "p-00001-of-00002.gguf"]),
                         "p-00001-of-00002.gguf")

    def test_sin_todas_las_partes_o_con_una_sola_no_hay_modelo_partido(self):
        for nombres in [[], ["p-00001-of-00001.gguf"], ["p-00001-of-00002.gguf"],
                        ["p-00002-of-00002.gguf", "p-00003-of-00002.gguf"], ["p.gguf", "q.gguf"],
                        ["p-00001-of-00002.gguf", "p.gguf"],
                        ["p-00001-of-00003.gguf", "p-00002-of-00003.gguf"]]:
            with self.subTest(nombres=nombres):
                with self.assertRaises(md.FalloDelMotorDiario):
                    md.primera_parte(nombres)


class PartirElModelo(unittest.TestCase):
    """`partir`, con un llama-gguf-split de mentira: solo se sustituye la ejecución."""

    def setUp(self):
        carpeta = tempfile.TemporaryDirectory()
        self.addCleanup(carpeta.cleanup)
        self.carpeta = Path(carpeta.name)
        self.modelo = self.carpeta / "modelo" / "m.gguf"
        self.ordenes = []

    def poner_el_programa(self, sistema):
        programa = self.carpeta / "motor" / "dentro" / md.BINARIO_DE_PARTIR[sistema]
        programa.parent.mkdir(parents=True)
        programa.write_bytes(b"")
        return programa

    def partir(self, sistema="linux", codigo=0, partes=2):
        def ejecutar(orden, tiempo):
            self.ordenes.append((orden, tiempo))
            for numero in range(1, partes + 1):
                Path(f"{orden[-1]}-{numero:05}-of-{partes:05}.gguf").write_bytes(b"")
            return codigo, "lo que dice el programa"

        with mock.patch.object(md, "ejecutar", ejecutar):
            return md.partir(sistema, self.modelo, self.carpeta)

    def test_parte_con_el_programa_del_paquete_y_devuelve_la_primera(self):
        for sistema in md.SISTEMAS:
            with self.subTest(sistema=sistema):
                programa = self.poner_el_programa(sistema)
                primera = self.partir(sistema)
                self.assertTrue(primera.is_file())
                self.assertTrue(primera.name.endswith("-00001-of-00002.gguf"))
                orden, tiempo = self.ordenes.pop()
                self.assertEqual(orden[:4], [str(programa), "--split", "--split-max-tensors",
                                             str(md.TENSORES_MAXIMOS_POR_PARTE)])
                self.assertEqual(orden[4], str(self.modelo))
                self.assertEqual(tiempo, md.TIEMPO_MAXIMO_DE_PARTIR)
                shutil.rmtree(self.carpeta / "motor")

    def test_las_partes_de_otra_ejecucion_no_se_mezclan(self):
        self.poner_el_programa("linux")
        self.partir(partes=3)
        self.assertTrue(self.partir(partes=2).name.endswith("-00001-of-00002.gguf"))

    def test_un_paquete_sin_el_programa_lo_nombra(self):
        (self.carpeta / "motor").mkdir()
        with self.assertRaises(md.FalloDelMotorDiario) as fallo:
            self.partir()
        self.assertIn("llama-gguf-split", str(fallo.exception))
        self.assertEqual(self.ordenes, [])

    def test_si_el_programa_falla_se_cuenta_su_codigo_y_su_salida(self):
        self.poner_el_programa("linux")
        with self.assertRaises(md.FalloDelMotorDiario) as fallo:
            self.partir(codigo=3)
        self.assertEqual(str(fallo.exception),
                         md.texto_no_se_parte(3, "lo que dice el programa"))


class ComprobacionDelModeloPartido(unittest.TestCase):
    """La orden `comprobar` con el modelo entero y el partido: qué etapa y qué código quedan."""

    ENTERO, PRIMERA = "m.gguf", "m-00001-of-00002.gguf"

    def setUp(self):
        carpeta = tempfile.TemporaryDirectory()
        self.addCleanup(carpeta.cleanup)
        self.carpeta = Path(carpeta.name)
        self.partes = self.carpeta / md.CARPETA_DE_LAS_PARTES

    def partir(self, *_argumentos):
        self.partes.mkdir()
        (self.partes / self.PRIMERA).write_bytes(b"")
        return self.partes / self.PRIMERA

    def comprobar_con(self, codigos, partir=None):
        """Lanza `comprobar` con el código que da el motor con cada fichero; una excepción se
        lanza. Devuelve el código de la orden, el resultado y los ficheros comprobados."""
        comprobados = []

        def ejecutar(orden, _tiempo):
            fichero = Path(orden[-1]).name
            comprobados.append(fichero)
            if isinstance(codigos[fichero], Exception):
                raise codigos[fichero]
            return codigos[fichero], f"tabla de {fichero}"

        ruta = self.carpeta / "resultado-windows.json"
        with mock.patch.object(md, "ejecutar", ejecutar), \
                mock.patch.object(md, "preparar",
                                  lambda *_: (Path("llama-server"), Path(self.ENTERO), {})), \
                mock.patch.object(md, "compilar", lambda: None), \
                mock.patch.object(md, "partir", partir or self.partir), \
                mock.patch("sys.stdout", new_callable=io.StringIO):
            codigo = md.comprobar(argparse.Namespace(
                sistema="windows", compilacion="b13368", carpeta=str(self.carpeta),
                resultado=str(ruta), entrada=""))
        return codigo, json.loads(ruta.read_text("utf-8")), comprobados

    def test_con_los_dos_bien_se_da_por_hecho_y_estan_las_dos_tablas(self):
        codigo, hecho, comprobados = self.comprobar_con({self.ENTERO: 0, self.PRIMERA: 0})
        self.assertEqual((codigo, hecho["etapa"], hecho["codigo"]), (0, md.ETAPA_HECHO, 0))
        self.assertEqual(comprobados, [self.ENTERO, self.PRIMERA])
        self.assertEqual(hecho["salida"], "\n\n".join([
            f"{md.MODELO_ENTERO}:\ntabla de {self.ENTERO}",
            f"{md.MODELO_PARTIDO}:\ntabla de {self.PRIMERA}"]))

    def test_las_partes_se_borran_al_terminar(self):
        for codigo_del_partido in [0, 1, OSError("sin disco")]:
            with self.subTest(codigo=codigo_del_partido):
                self.comprobar_con({self.ENTERO: 0, self.PRIMERA: codigo_del_partido})
                self.assertFalse(self.partes.exists())

    def test_si_falla_solo_el_partido_no_se_da_por_buena(self):
        codigo, hecho, _ = self.comprobar_con({self.ENTERO: 0, self.PRIMERA: 1})
        self.assertEqual((codigo, hecho["etapa"], hecho["codigo"]),
                         (1, md.ETAPA_COMPROBAR_PARTIDO, 1))
        self.assertEqual(md.que_se_abre([resultado("linux"), hecho], True), md.ABRIR_EL_AVISO)

    def test_un_motor_que_falla_o_no_termina_acusa_al_motor(self):
        for codigos in [{self.ENTERO: 1}, {self.ENTERO: 0, self.PRIMERA: 1},
                        {self.ENTERO: md.FalloAjeno("no terminó")}]:
            with self.subTest(codigos=codigos):
                _, hecho, _ = self.comprobar_con(codigos)
                self.assertEqual(hecho["fallo"], md.FALLO_DEL_MOTOR)

    def test_si_no_se_puede_lanzar_programator_no_se_acusa_al_motor(self):
        _, hecho, _ = self.comprobar_con({self.ENTERO: OSError("sin memoria")})
        self.assertEqual((hecho["etapa"], hecho["fallo"]), (md.ETAPA_COMPROBAR, md.FALLO_AJENO))

    def test_si_el_partido_no_termina_no_queda_el_codigo_del_entero(self):
        fallo = md.FalloAjeno("no terminó")
        codigo, hecho, _ = self.comprobar_con({self.ENTERO: 0, self.PRIMERA: fallo})
        self.assertEqual((codigo, hecho["etapa"], hecho["codigo"]),
                         (1, md.ETAPA_COMPROBAR_PARTIDO, None))
        self.assertIn("no terminó", hecho["salida"])

    def test_si_falla_el_entero_no_se_parte(self):
        codigo, hecho, comprobados = self.comprobar_con({self.ENTERO: 1}, _no_debia_llegar)
        self.assertEqual((codigo, hecho["etapa"], hecho["codigo"]), (1, md.ETAPA_COMPROBAR, 1))
        self.assertEqual(comprobados, [self.ENTERO])

    def test_si_no_se_puede_partir_se_queda_en_su_etapa(self):
        def partir(*_argumentos):
            raise md.FalloDelMotorDiario("sin llama-gguf-split")

        codigo, hecho, _ = self.comprobar_con({self.ENTERO: 0}, partir)
        self.assertEqual((codigo, hecho["etapa"], hecho["fallo"]),
                         (1, md.ETAPA_PARTIR, md.FALLO_AJENO))
        self.assertIn(f"tabla de {self.ENTERO}", hecho["salida"])
        self.assertIn("sin llama-gguf-split", hecho["salida"])


class DeQueEsElFallo(unittest.TestCase):
    """La orden `comprobar` cuando algo falla antes de probar el motor."""

    def comprobar(self, **sustitutos):
        with tempfile.TemporaryDirectory() as carpeta:
            ruta = Path(carpeta) / "resultado-linux.json"
            sustitutos = {"compilar": _no_debia_llegar, "ejecutar": _no_debia_llegar, **sustitutos}
            with mock.patch.multiple(md, **sustitutos), \
                    mock.patch("sys.stdout", new_callable=io.StringIO):
                self.assertEqual(md.comprobar(argparse.Namespace(
                    sistema="linux", compilacion="b13368", carpeta=carpeta, resultado=str(ruta),
                    entrada="")), 1)
            return json.loads(ruta.read_text("utf-8"))

    def bajando(self, datos, esperado):
        """El resultado cuando el paquete del motor debía ser `esperado` y llegan `datos`."""
        nombre = md.nombre_del_paquete(md.PAQUETES_DE_CPU["linux"], "b13368")
        publicacion = {"assets": [{
            "name": nombre, "size": len(esperado), "browser_download_url": "https://x/p",
            "digest": "sha256:" + hashlib.sha256(esperado).hexdigest()}]}
        with mock.patch("urllib.request.urlopen", lambda *_args, **_mas: io.BytesIO(datos)):
            return self.comprobar(leer_api=lambda _ruta: publicacion)

    def test_los_fallos_de_red_y_de_la_api_son_ajenos(self):
        # Se cierra a mano: al recogerlo sin cerrar, Python avisa en la salida de error, y puede
        # hacerlo en mitad de otra prueba que la esté mirando.
        caido = urllib.error.HTTPError("https://x", 503, "caído", {}, io.BytesIO())
        self.addCleanup(caido.close)
        for fallo in [urllib.error.URLError("sin red"), TimeoutError("tarde"), KeyError("assets"),
                      caido, http.client.IncompleteRead(b"", 5), json.JSONDecodeError("mal", "<", 0),
                      OSError(28, "No space left on device")]:
            with self.subTest(fallo=type(fallo).__name__):
                hecho = self.comprobar(leer_api=mock.Mock(side_effect=fallo))
                self.assertEqual((hecho["etapa"], hecho["fallo"]),
                                 (md.ETAPA_PREPARAR, md.FALLO_AJENO))
                self.assertIn(type(fallo).__name__, hecho["salida"])

    def test_un_paquete_publicado_roto_deja_su_resultado_con_la_causa(self):
        for caso, datos in paquetes_rotos().items():
            if not caso.startswith("p.tar.gz"):
                continue
            with self.subTest(caso=caso):
                hecho = self.bajando(datos, datos)
                self.assertEqual((hecho["etapa"], hecho["fallo"]),
                                 (md.ETAPA_PREPARAR, md.FALLO_DEL_MOTOR))
                self.assertIn("no se puede descomprimir", hecho["salida"])

    def test_una_direccion_que_no_esta_se_dice_y_no_parece_un_corte_de_red(self):
        ruta = "/repos/o/r/releases/latest"
        direccion = f"{md.API_DE_GITHUB}{ruta}"
        paquete = md.Paquete("p", direccion, HUELLA, 1)
        with tempfile.TemporaryDirectory() as carpeta:
            for lanzar in [lambda: md.leer_api(ruta), lambda: md.leer_texto(direccion),
                           lambda: md.bajar(paquete, Path(carpeta) / "p")]:
                falta = urllib.error.HTTPError(direccion, 404, "Not Found", {}, io.BytesIO())
                with mock.patch("urllib.request.urlopen", side_effect=falta), \
                        self.assertRaises(md.FalloAjeno) as fallo:
                    lanzar()
                self.assertEqual(str(fallo.exception), md.texto_direccion_que_no_esta(direccion))
                self.assertTrue(falta.closed)

    def test_un_servidor_caido_no_se_dice_como_una_direccion_que_no_esta(self):
        caido = urllib.error.HTTPError("https://x", 503, "caído", {}, io.BytesIO())
        self.addCleanup(caido.close)
        with mock.patch("urllib.request.urlopen", side_effect=caido), \
                self.assertRaises(urllib.error.HTTPError) as fallo:
            md.leer_texto("https://x")
        self.assertIs(fallo.exception, caido)

    def test_una_publicacion_a_medio_subir_es_ajena(self):
        hecho = self.comprobar(leer_api=lambda _ruta: {"assets": []})
        self.assertEqual(hecho["fallo"], md.FALLO_AJENO)

    def test_una_descarga_cortada_es_ajena_y_una_entera_que_no_casa_no(self):
        for datos, esperado in [(b"abc", md.FALLO_AJENO), (b"abcdeX", md.FALLO_DE_LA_DESCARGA),
                                (b"abcdefg", md.FALLO_DE_LA_DESCARGA)]:
            with self.subTest(datos=datos):
                self.assertEqual(self.bajando(datos, b"abcdef")["fallo"], esperado)

    def test_si_no_se_compila_programator_es_ajeno(self):
        def compilar():
            raise md.FalloDelMotorDiario("error: could not compile")

        hecho = self.comprobar(preparar=lambda *_: (Path("b"), Path("m"), {}), compilar=compilar)
        self.assertEqual((hecho["etapa"], hecho["fallo"]), (md.ETAPA_COMPILAR, md.FALLO_AJENO))

    def test_un_paquete_bien_bajado_sin_el_motor_acusa_al_motor(self):
        with mock.patch.multiple(md, bajar=lambda _paquete, destino: destino,
                                 paquete_de=lambda *_: md.Paquete("p", "u", "h", 1),
                                 descomprimir=lambda _archivo, destino: destino.mkdir()):
            hecho = self.comprobar(leer_api=lambda _ruta: {})
        self.assertEqual(hecho["fallo"], md.FALLO_DEL_MOTOR)


class ConsultaPedidaAMano(unittest.TestCase):
    """`consultar` con una compilación pedida a mano, con la lista y GitHub sustituidos."""

    def consultar(self, compilacion, titulos=(), autor="app/github-actions"):
        salidas = {}
        impreso = io.StringIO()
        with tempfile.TemporaryDirectory() as carpeta:
            lista = Path(carpeta) / "compatibles.toml"
            lista.write_text(LISTA_DE_DOS, encoding="utf-8")
            with mock.patch.object(md, "LISTA_DE_COMPATIBLES", str(lista)), \
                    mock.patch.object(md, "abiertos",
                                      return_value=[{"number": 1, "title": t,
                                                     "author": {"login": autor}} for t in titulos]), \
                    mock.patch.object(md, "escribir_salida_del_flujo", salidas.update), \
                    mock.patch("sys.stdout", impreso):
                md.consultar(argparse.Namespace(compilacion=compilacion))
        return salidas, impreso.getvalue()

    def test_la_que_ya_esta_en_la_lista_no_se_comprueba_y_lo_dice(self):
        salidas, impreso = self.consultar("b12977")
        self.assertEqual(salidas["comprobar"], "false")
        self.assertIn("ya está en", impreso)

    def test_sin_pedirla_a_mano_solo_la_para_un_aviso_del_flujo(self):
        texto = "b13368\n"
        estable = {"tag_name": "v1.2.0", "assets": [{
            "name": md.FICHERO_DE_LA_COMPILACION, "size": len(texto), "browser_download_url": "u",
            "digest": "sha256:" + hashlib.sha256(texto.encode()).hexdigest()}]}
        titulos = [md.TITULO_DEL_AVISO.format(compilacion="b13368")]
        with mock.patch.multiple(md, leer_api=lambda _ruta: estable, leer_texto=lambda *_: texto):
            for autor, esperado in [(md.AUTOR_DE_LOS_AVISOS, "false"), ("alguien", "true")]:
                with self.subTest(autor=autor):
                    salidas, _ = self.consultar("", titulos, autor)
                    self.assertEqual(salidas["comprobar"], esperado)

    def test_la_que_no_esta_se_comprueba_aunque_tenga_su_aviso_abierto(self):
        salidas, impreso = self.consultar("b13368", [md.TITULO_DEL_AVISO.format(compilacion="b13368")])
        self.assertEqual(salidas["comprobar"], "true")
        self.assertIn("pedida a mano", impreso)


class Informar(unittest.TestCase):
    """Qué se abre en GitHub según los resultados y si llegó la lista nueva."""

    def test_la_decision_de_que_se_abre(self):
        bien = [resultado("linux"), resultado("windows")]
        mal = [resultado("linux"), resultado("windows", etapa="comprobar", codigo=1)]
        ajeno = resultado("linux", "preparar", None, fallo=md.FALLO_AJENO)
        alterada = resultado("windows", "preparar", None, fallo=md.FALLO_DE_LA_DESCARGA)
        casos = [
            (bien, True, md.ABRIR_LA_PETICION),
            (bien, False, md.ABRIR_EL_AVISO_SIN_LA_LISTA),
            (mal, True, md.ABRIR_EL_AVISO),
            (mal, False, md.ABRIR_EL_AVISO),
            # Un sistema sin resultado o con un fallo ajeno no dice que la compilación rompa nada.
            ([], False, md.ABRIR_EL_AVISO_SIN_COMPROBAR),
            ([resultado("linux")], True, md.ABRIR_EL_AVISO_SIN_COMPROBAR),
            ([ajeno, resultado("windows")], True, md.ABRIR_EL_AVISO_SIN_COMPROBAR),
            # Pero si el otro falla por el motor, o una descarga está alterada, eso es lo que cuenta.
            ([ajeno, mal[1]], True, md.ABRIR_EL_AVISO),
            ([mal[1]], True, md.ABRIR_EL_AVISO),
            ([ajeno, alterada], True, md.ABRIR_EL_AVISO_DE_LA_DESCARGA),
            ([resultado("linux", "comprobar", 1), alterada], True, md.ABRIR_EL_AVISO_DE_LA_DESCARGA),
        ]
        for resultados, llego, esperado in casos:
            with self.subTest(llego=llego, esperado=esperado):
                self.assertEqual(md.que_se_abre(resultados, llego), esperado)

    def informar(self, resultados, con_la_lista, abiertos=()):
        avisos, peticiones, self.de_gh = [], [], []
        with tempfile.TemporaryDirectory() as carpeta:
            resultados_en = Path(carpeta) / "resultados"
            for uno in resultados:
                destino = resultados_en / f"resultado-{uno['sistema']}"
                destino.mkdir(parents=True)
                (destino / f"resultado-{uno['sistema']}.json").write_text(json.dumps(uno), "utf-8")
                if con_la_lista and uno["sistema"] == "linux":
                    (destino / "compatibles.toml").write_text(LISTA_DE_DOS, "utf-8")
            with mock.patch.object(md, "abrir_el_aviso",
                                   lambda titulo, cuerpo: avisos.append(
                                       (titulo, Path(cuerpo).read_text("utf-8")))), \
                    mock.patch.object(md, "abrir_la_peticion",
                                      lambda *argumentos: peticiones.append(argumentos)), \
                    mock.patch.object(md, "abiertos", lambda tipo: [
                        {"number": numero, "title": titulo.format(compilacion="b13368"),
                         "author": {"login": md.AUTOR_DE_LOS_AVISOS}}
                        for numero, titulo in enumerate(abiertos, 1)]), \
                    mock.patch.object(md, "gh", lambda *orden: self.de_gh.append(orden)):
                codigo = md.informar(argparse.Namespace(compilacion="b13368", estable="v1.2.0",
                                                        resultados=str(resultados_en)))
        return codigo, avisos, peticiones

    def test_todo_verde_sin_la_lista_abre_el_aviso_que_lo_dice_y_no_el_de_rotura(self):
        codigo, avisos, peticiones = self.informar([resultado("linux"), resultado("windows")], False)
        self.assertEqual(codigo, 0)
        self.assertEqual(peticiones, [])
        self.assertEqual(len(avisos), 1)
        titulo, cuerpo = avisos[0]
        self.assertEqual(titulo, md.TITULO_DEL_AVISO_SIN_LA_LISTA.format(compilacion="b13368"))
        self.assertNotIn("rompe", titulo)
        self.assertIn("compatibles.toml", cuerpo)
        self.assertIn("no ha llegado la lista nueva", cuerpo)

    def test_con_un_fallo_el_aviso_es_el_de_rotura(self):
        resultados = [resultado("linux"), resultado("windows", etapa="comprobar", codigo=1)]
        _, avisos, peticiones = self.informar(resultados, True)
        self.assertEqual(peticiones, [])
        self.assertEqual([titulo for titulo, _ in avisos],
                         [md.TITULO_DEL_AVISO.format(compilacion="b13368")])

    def test_si_falla_solo_el_partido_el_aviso_de_rotura_lo_dice(self):
        resultados = [resultado("linux"), resultado("windows", "comprobar partido", 1)]
        _, avisos, peticiones = self.informar(resultados, True)
        self.assertEqual(peticiones, [])
        titulo, cuerpo = avisos[0]
        self.assertEqual(titulo, md.TITULO_DEL_AVISO.format(compilacion="b13368"))
        self.assertIn(md.texto_falla_solo_el_partido("b13368", ["windows"]), cuerpo)

    def test_si_falla_el_entero_el_aviso_no_habla_del_partido(self):
        resultados = [resultado("linux"), resultado("windows", "comprobar", 1)]
        _, avisos, _ = self.informar(resultados, True)
        self.assertNotIn("partido", avisos[0][1])

    def test_con_un_fallo_ajeno_el_aviso_no_dice_que_rompa_y_se_vuelve_a_probar(self):
        resultados = [resultado("linux", "partir", fallo=md.FALLO_AJENO), resultado("windows")]
        codigo, avisos, peticiones = self.informar(resultados, False)
        self.assertEqual((codigo, peticiones, len(avisos)), (0, [], 1))
        titulo, cuerpo = avisos[0]
        self.assertEqual(titulo, md.TITULO_DEL_AVISO_SIN_COMPROBAR.format(compilacion="b13368"))
        self.assertNotIn("rompe", titulo)
        self.assertIn("llama-gguf-split", cuerpo)
        self.assertIn("### linux", cuerpo)
        self.assertTrue(md.hay_que_comprobar("b13368", set(), {titulo}, False)[0])

    def test_una_descarga_alterada_tiene_su_aviso_y_espera_a_una_persona(self):
        alterada = resultado("linux", "preparar", None, "la huella de «x»", md.FALLO_DE_LA_DESCARGA)
        _, avisos, peticiones = self.informar([alterada, resultado("windows")], False)
        self.assertEqual((peticiones, len(avisos)), ([], 1))
        titulo, cuerpo = avisos[0]
        self.assertEqual(titulo, md.TITULO_DEL_AVISO_DE_LA_DESCARGA.format(compilacion="b13368"))
        self.assertIn("la huella de «x»", cuerpo)
        self.assertFalse(md.hay_que_comprobar("b13368", set(), {titulo}, False)[0])
        self.assertTrue(md.hay_que_comprobar("b13368", set(), {titulo}, True)[0])

    def test_los_avisos_pasajeros_se_cierran_cuando_se_abre_otra_cosa(self):
        bien = [resultado("linux"), resultado("windows")]
        roto = [resultado("linux"), resultado("windows", "comprobar", 1)]
        ajeno = [resultado("linux", "preparar", None, fallo=md.FALLO_AJENO), resultado("windows")]
        # Se numeran desde 1: rotura, descarga, sin la lista, sin comprobar.
        abiertos = [md.TITULO_DEL_AVISO, md.TITULO_DEL_AVISO_DE_LA_DESCARGA,
                    md.TITULO_DEL_AVISO_SIN_LA_LISTA, md.TITULO_DEL_AVISO_SIN_COMPROBAR]
        for nombre, resultados, con_la_lista, cerrados in [
            ("pasa", bien, True, ["3", "4"]),
            ("rompe", roto, False, ["3", "4"]),
            ("sin la lista", bien, False, ["4"]),
            ("sigue sin comprobar", ajeno, False, ["3"]),
        ]:
            with self.subTest(nombre=nombre):
                self.informar(resultados, con_la_lista, abiertos)
                self.assertEqual([orden[:3] for orden in self.de_gh],
                                 [("issue", "close", numero) for numero in cerrados])

    def test_los_sin_comprobar_de_antes_se_cierran_diciendo_cual_los_sustituye(self):
        self.informar([resultado("linux"), resultado("windows")], True,
                      ["llama.cpp b9999 sin comprobar"])
        self.assertEqual([orden[:4] for orden in self.de_gh],
                         [("issue", "close", "1", "--comment")])
        self.assertIn("Lo sustituye b13368", self.de_gh[0][4])

    def test_sin_avisos_pasajeros_abiertos_no_se_cierra_nada(self):
        self.informar([resultado("linux"), resultado("windows")], True)
        self.assertEqual(self.de_gh, [])

    def test_todo_verde_con_la_lista_abre_la_peticion(self):
        _, avisos, peticiones = self.informar([resultado("linux"), resultado("windows")], True)
        self.assertEqual(avisos, [])
        self.assertEqual(len(peticiones), 1)
        self.assertEqual(peticiones[0][0], "b13368")


class AvisosQueSeCierran(unittest.TestCase):
    """Qué avisos deja cerrados una comprobación, y cuáles no toca."""

    def cerrados(self, titulo, que, autor="app/github-actions"):
        aviso = {"number": 7, "title": titulo, "author": {"login": autor}}
        return md.avisos_que_cerrar([aviso], "b13368", que, "u")

    def test_con_un_resultado_se_cierran_los_que_pasaron_sin_la_lista_anteriores(self):
        titulo = md.TITULO_DEL_AVISO_SIN_LA_LISTA.format(compilacion="b9999")
        for que in [md.ABRIR_LA_PETICION, md.ABRIR_EL_AVISO, md.ABRIR_EL_AVISO_SIN_LA_LISTA]:
            with self.subTest(que=que):
                self.assertEqual(self.cerrados(titulo, que),
                                 [(7, md.texto_aviso_sustituido("b13368", "u"))])
        self.assertEqual(self.cerrados(titulo, md.ABRIR_EL_AVISO_SIN_COMPROBAR), [])
        self.assertEqual(self.cerrados(titulo, md.ABRIR_LA_PETICION, "alguien"), [])

    def test_solo_se_pone_al_dia_un_aviso_del_flujo(self):
        de_una_persona = {"number": 4, "title": "t", "author": {"login": "alguien"}}
        del_flujo = {"number": 5, "title": "t", "author": {"login": "app/github-actions"}}
        for abiertos, esperado in [([de_una_persona], ("issue", "create")),
                                   ([de_una_persona, del_flujo], ("issue", "edit", "5"))]:
            with self.subTest(esperado=esperado), \
                    mock.patch.object(md, "abiertos", return_value=abiertos), \
                    mock.patch.object(md, "gh") as gh:
                md.abrir_el_aviso("t", Path("cuerpo.md"))
                self.assertEqual(gh.call_count, 1)
                self.assertEqual(gh.call_args.args[:len(esperado)], esperado)

    def test_solo_se_pone_al_dia_una_peticion_del_flujo(self):
        titulo = md.TITULO_DE_LA_PETICION.format(compilacion="b13368")
        de_una_persona = {"number": 9, "title": titulo, "author": {"login": "alguien"}}
        del_flujo = {"number": 10, "title": titulo, "author": {"login": "app/github-actions"}}
        for abiertos, esperado in [([], ("pr", "create")), ([de_una_persona], ("pr", "create")),
                                   ([de_una_persona, del_flujo], ("pr", "edit", "10"))]:
            with self.subTest(esperado=esperado), \
                    mock.patch.object(md, "abiertos", return_value=abiertos), \
                    mock.patch.object(md, "git"), mock.patch.object(md.shutil, "copyfile"), \
                    mock.patch.object(md, "gh") as gh:
                md.abrir_la_peticion("b13368", Path("compatibles.toml"), Path("cuerpo.md"))
                self.assertEqual(gh.call_count, 1)
                self.assertEqual(gh.call_args.args[:len(esperado)], esperado)

    def test_con_un_resultado_se_cierran_los_sin_comprobar_anteriores(self):
        # b9999 es anterior aunque como texto vaya detrás.
        for que in [md.ABRIR_LA_PETICION, md.ABRIR_EL_AVISO, md.ABRIR_EL_AVISO_SIN_LA_LISTA]:
            for vieja in ["b9999", "b13367"]:
                with self.subTest(que=que, vieja=vieja):
                    self.assertEqual(self.cerrados(f"llama.cpp {vieja} sin comprobar", que),
                                     [(7, md.texto_aviso_sustituido("b13368", "u"))])

    def test_sin_un_resultado_no_se_cierran_los_anteriores(self):
        for que in [md.ABRIR_EL_AVISO_SIN_COMPROBAR, md.ABRIR_EL_AVISO_DE_LA_DESCARGA]:
            with self.subTest(que=que):
                self.assertEqual(self.cerrados("llama.cpp b13367 sin comprobar", que), [])

    def test_no_se_cierran_los_de_una_mas_nueva_ni_los_que_esperan_a_una_persona(self):
        titulos = ["llama.cpp b13369 sin comprobar", "llama.cpp b13367 sin comprobar en mi equipo",
                   "Con llama.cpp b13367 sin comprobar", "otra cosa"]
        titulos += [titulo.format(compilacion=compilacion) for compilacion in ["b13367", "b13368"]
                    for titulo in md.TITULOS_QUE_ESPERAN_A_UNA_PERSONA]
        for titulo in titulos:
            with self.subTest(titulo=titulo):
                self.assertEqual(self.cerrados(titulo, md.ABRIR_LA_PETICION), [])

    def test_no_se_cierra_ninguno_de_una_persona(self):
        for titulo in ["llama.cpp b13367 sin comprobar", "llama.cpp b13368 sin comprobar"]:
            for autor in ["alguien", "github-actions", None]:
                with self.subTest(titulo=titulo, autor=autor):
                    self.assertEqual(self.cerrados(titulo, md.ABRIR_LA_PETICION, autor), [])
            borrado = {"number": 7, "title": titulo, "author": None}
            self.assertEqual(md.avisos_que_cerrar([borrado], "b13368", md.ABRIR_LA_PETICION, "u"), [])

    def test_a_gh_se_le_pide_el_autor(self):
        with mock.patch.object(md, "gh", mock.Mock(return_value="[]")) as gh:
            md.abiertos("issue")
        self.assertIn("author", gh.call_args.args[-1].split(","))


class ErroresDeLaOrden(unittest.TestCase):
    """`main` cuenta en una línea, sin traza, cualquier fallo previsible de la orden."""

    def lanzar_con(self, fallo):
        def falla(_argumentos):
            raise fallo

        errores = io.StringIO()
        with mock.patch.object(md, "consultar", falla), \
                mock.patch("sys.argv", ["motor_diario.py", "consultar"]), \
                mock.patch("sys.stderr", errores):
            codigo = md.main()
        return codigo, errores.getvalue()

    def test_los_fallos_ajenos_salen_con_su_tipo_y_codigo_1(self):
        for fallo in [
            urllib.error.URLError("sin red"),
            FileNotFoundError(2, "No such file or directory", "gh"),
            KeyError("tag_name"),
            json.JSONDecodeError("no es JSON", "x", 0),
            TypeError("int() argument must be a string"),
        ]:
            with self.subTest(fallo=type(fallo).__name__):
                codigo, errores = self.lanzar_con(fallo)
                self.assertEqual(codigo, 1)
                self.assertEqual(errores, md.texto_fallo_ajeno_en_el_registro(fallo) + "\n")

    def test_los_fallos_propios_salen_sin_el_tipo(self):
        codigo, errores = self.lanzar_con(md.FalloDelMotorDiario("sin estable"))
        self.assertEqual(codigo, 1)
        self.assertEqual(errores, "motor-diario: sin estable\n")


class SalidaSinColores(unittest.TestCase):
    """Lo que escribe una orden llega como texto: se busca en él y se copia en GitHub."""

    def test_se_quitan_los_colores_y_los_enlaces_y_nada_mas(self):
        for con_colores, limpia in [
            ("\x1b[1m\x1b[91merror\x1b[0m: x", "error: x"),
            ("\x1b[38;5;9mrojo\x1b[K\n", "rojo\n"),
            ("\x1b]8;;https://x\x1b\\perfil\x1b]8;;\x1b\\ [1m]", "perfil [1m]"),
            ("a\x1b]0;título\x07b", "ab"),
            ("arquitecturas = [\n]\n", "arquitecturas = [\n]\n"),
        ]:
            with self.subTest(con_colores=con_colores):
                self.assertEqual(md.sin_colores(con_colores), limpia)

    def test_ejecutar_los_quita_de_la_salida_normal_y_de_la_de_error(self):
        programa = ("import sys; sys.stdout.write('\x1b[32mbien\x1b[0m '); sys.stdout.flush(); "
                    "sys.stderr.write('\x1b[31mmal\x1b[0m')")
        self.assertEqual(md.ejecutar([sys.executable, "-c", programa], 60), (0, "bien mal"))


class EntornoDeLasOrdenes(unittest.TestCase):
    """Lo que se compila o se baja no recibe las claves del flujo; `gh` y `git`, sí."""

    ENTORNO = {"GITHUB_TOKEN": "clave-api", "GH_TOKEN": "clave-gh", "OTRA": "valor"}

    def entorno_de(self, lanzar):
        recibido = {}

        class Proceso:
            """La orden lanzada, sin lanzar nada: anota con qué se creó y cuánto se la espera."""

            returncode = 0

            def __init__(self, orden, **opciones):
                recibido.update(orden=orden, **opciones)

            def __enter__(self):
                return self

            def __exit__(self, *_fallo):
                return False

            def communicate(self, timeout=None):
                recibido["timeout"] = timeout
                return "", ""

        with mock.patch.dict(os.environ, self.ENTORNO), \
                mock.patch.object(md.subprocess, "Popen", Proceso):
            lanzar()
        return recibido

    def test_cargo_y_programator_no_reciben_las_claves(self):
        for orden in [["cargo", "build"], ["target/release/programator", "--comprobar-motor"]]:
            with self.subTest(orden=orden[0]):
                entorno = self.entorno_de(lambda: md.ejecutar(orden, 5))["env"]
                self.assertNotIn("GITHUB_TOKEN", entorno)
                self.assertNotIn("GH_TOKEN", entorno)
                self.assertEqual(entorno["OTRA"], "valor")

    def test_gh_y_git_reciben_su_entorno_y_su_tiempo(self):
        for lanzar in [lambda: md.gh("issue", "list"), lambda: md.git("status")]:
            recibido = self.entorno_de(lanzar)
            with self.subTest(orden=recibido["orden"][0]):
                self.assertEqual(recibido["env"]["GH_TOKEN"], "clave-gh")
                self.assertEqual(recibido["timeout"], md.TIEMPO_MAXIMO_DE_GH_Y_GIT)

    def test_las_claves_se_quitan_sin_mirar_mayusculas(self):
        self.assertEqual(md.entorno_sin_claves({"github_token": "x", "Gh_Token": "y", "PATH": "p"}),
                         {"PATH": "p"})


@unittest.skipUnless(os.name == "posix", "el grupo de la orden solo existe en Linux, donde corre la CI")
class OrdenQueSePasaDeTiempo(unittest.TestCase):
    """Al vencer el tiempo de una orden muere también lo que ella lanzó: un `cargo` cortado no
    puede dejar sus compilaciones o sus pruebas corriendo."""

    def test_al_vencer_el_tiempo_muere_tambien_el_nieto(self):
        with tempfile.TemporaryDirectory() as carpeta:
            fichero = Path(carpeta) / "nieto.pid"
            orden = ["sh", "-c", 'sleep 30 & echo $! > "$0"; wait', str(fichero)]
            inicio = time.monotonic()
            with self.assertRaises(md.FalloAjeno):
                md.ejecutar(orden, 2)
            tardo = time.monotonic() - inicio
            nieto = int(fichero.read_text(encoding="utf-8"))
            vivo = _sigue_vivo_tras(nieto, 5)
            if vivo:
                os.kill(nieto, 9)
            self.assertFalse(vivo, f"el nieto {nieto} sigue vivo")
            # Si el nieto no muriera con la orden, la orden esperaría a que soltara su salida, y el
            # nieto, que vive 30 segundos, ya estaría muerto al mirarlo.
            self.assertLess(tardo, MARGEN_DE_LA_ORDEN_CORTADA_S, f"la orden cortada tardó {tardo:.1f} s")


# Lo más que puede tardar en volver una orden de 2 segundos cortada al vencer: su tiempo y holgura
# para la carga de la máquina, lejos de los 30 segundos que vive el nieto.
MARGEN_DE_LA_ORDEN_CORTADA_S = 15


def _sigue_vivo_tras(proceso, segundos):
    """Si `proceso` sigue existiendo pasados, como mucho, `segundos`."""
    limite = time.monotonic() + segundos
    while time.monotonic() < limite:
        try:
            os.kill(proceso, 0)
        except ProcessLookupError:
            return False
        time.sleep(0.1)
    return True


def _no_debia_llegar(*_argumentos, **_opciones):
    raise AssertionError("con una compilación que no vale no se toca la red, GitHub ni el disco")


class CompilacionPedida(unittest.TestCase):
    """Las tres órdenes validan --compilacion antes de hacer nada: una que no es bNNNNN no llega a
    la red, a GitHub ni a los paquetes. Lo que harían después se sustituye por una función que
    falla la prueba si se llama."""

    QUE_NO_VALE = "b12977; echo"

    def setUp(self):
        for nombre in ["leer_api", "leer_texto", "bajar", "ejecutar", "gh", "git", "abiertos",
                       "preparar", "compilar", "partir", "abrir_el_aviso", "abrir_la_peticion"]:
            parche = mock.patch.object(md, nombre, _no_debia_llegar)
            parche.start()
            self.addCleanup(parche.stop)

    def test_consultar_la_valida(self):
        with self.assertRaises(md.FalloDelMotorDiario):
            md.consultar(argparse.Namespace(compilacion=self.QUE_NO_VALE))

    def test_comprobar_la_valida(self):
        with tempfile.TemporaryDirectory() as carpeta:
            argumentos = argparse.Namespace(
                sistema="linux",
                compilacion=self.QUE_NO_VALE,
                carpeta=carpeta,
                resultado=str(Path(carpeta) / "resultado-linux.json"),
                entrada="",
            )
            with self.assertRaises(md.FalloDelMotorDiario):
                md.comprobar(argumentos)
            self.assertFalse((Path(carpeta) / "resultado-linux.json").exists())

    def test_informar_la_valida(self):
        with tempfile.TemporaryDirectory() as carpeta:
            argumentos = argparse.Namespace(
                compilacion=self.QUE_NO_VALE,
                estable="v1.1.1",
                resultados=str(Path(carpeta) / "resultados"),
            )
            with self.assertRaises(md.FalloDelMotorDiario):
                md.informar(argumentos)
            self.assertFalse((Path(carpeta) / "resultados").exists())


if __name__ == "__main__":
    unittest.main()
