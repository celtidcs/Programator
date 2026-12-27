"""Pruebas de la lógica que decide de la comprobación diaria del motor (motor_diario.py).

Prueban sobre todo funciones puras; la orden `comprobar` se prueba con la red, la compilación y
Programator sustituidos. No tocan la red, ni GitHub, ni el disco fuera de una carpeta temporal
propia. Se lanzan desde la raíz del repositorio con:

    python3 -m unittest discover -s herramientas/motor-diario -p "prueba_*.py"
"""

import argparse
import io
import json
import os
import tarfile
import tempfile
import time
import unittest
import urllib.error
import zipfile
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


def resultado(sistema, etapa="hecho", codigo=0, salida="tabla"):
    return {"sistema": sistema, "etapa": etapa, "codigo": codigo, "salida": salida}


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
    def test_todo_bien_solo_con_los_dos_sistemas_hechos_y_en_cero(self):
        bien = [resultado("linux"), resultado("windows")]
        self.assertTrue(md.todo_bien(bien))
        self.assertFalse(md.todo_bien(bien[:1]))
        self.assertFalse(md.todo_bien([resultado("linux"), resultado("windows", codigo=1)]))
        self.assertFalse(md.todo_bien([resultado("linux"), resultado("windows", etapa="preparar")]))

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
            ("leer_texto", lambda *_: "fuente"),
        ]:
            parche = mock.patch.object(md, nombre, sustituto)
            parche.start()
            self.addCleanup(parche.stop)

    def comprobar_con(self, listas):
        self.tiempos = {}

        def ejecutar(orden, tiempo):
            self.tiempos[orden[1]] = tiempo
            return (0, listas) if "--listas-del-motor" in orden else (0, "tabla")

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
        self.assertFalse(md.todo_bien([hecho, resultado("windows")]))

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

    def test_las_listas_tienen_su_propio_tiempo_maximo(self):
        self.comprobar_con(listas_en_toml(ARQUITECTURAS_B12977, PRE_TOKENIZADORES_B12977))
        self.assertEqual(self.tiempos["--listas-del-motor"], md.TIEMPO_MAXIMO_DE_LAS_LISTAS)
        self.assertEqual(self.tiempos["--comprobar-motor"], md.TIEMPO_MAXIMO_DE_LA_COMPROBACION)


class ConsultaPedidaAMano(unittest.TestCase):
    """`consultar` con una compilación pedida a mano, con la lista y GitHub sustituidos."""

    def consultar(self, compilacion, titulos=()):
        salidas = {}
        impreso = io.StringIO()
        with tempfile.TemporaryDirectory() as carpeta:
            lista = Path(carpeta) / "compatibles.toml"
            lista.write_text(LISTA_DE_DOS, encoding="utf-8")
            with mock.patch.object(md, "LISTA_DE_COMPATIBLES", str(lista)), \
                    mock.patch.object(md, "abiertos",
                                      return_value=[{"number": 1, "title": t} for t in titulos]), \
                    mock.patch.object(md, "escribir_salida_del_flujo", salidas.update), \
                    mock.patch("sys.stdout", impreso):
                md.consultar(argparse.Namespace(compilacion=compilacion))
        return salidas, impreso.getvalue()

    def test_la_que_ya_esta_en_la_lista_no_se_comprueba_y_lo_dice(self):
        salidas, impreso = self.consultar("b12977")
        self.assertEqual(salidas["comprobar"], "false")
        self.assertIn("ya está en", impreso)

    def test_la_que_no_esta_se_comprueba_aunque_tenga_su_aviso_abierto(self):
        salidas, impreso = self.consultar("b13368", [md.TITULO_DEL_AVISO.format(compilacion="b13368")])
        self.assertEqual(salidas["comprobar"], "true")
        self.assertIn("pedida a mano", impreso)


class Informar(unittest.TestCase):
    """Qué se abre en GitHub según los resultados y si llegó la lista nueva."""

    def test_la_decision_de_que_se_abre(self):
        bien = [resultado("linux"), resultado("windows")]
        mal = [resultado("linux"), resultado("windows", etapa="comprobar", codigo=1)]
        casos = [
            (bien, True, md.ABRIR_LA_PETICION),
            (bien, False, md.ABRIR_EL_AVISO_SIN_LA_LISTA),
            (mal, True, md.ABRIR_EL_AVISO),
            (mal, False, md.ABRIR_EL_AVISO),
            ([], False, md.ABRIR_EL_AVISO),
        ]
        for resultados, llego, esperado in casos:
            with self.subTest(llego=llego, esperado=esperado):
                self.assertEqual(md.que_se_abre(resultados, llego), esperado)

    def informar(self, resultados, con_la_lista):
        avisos, peticiones = [], []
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
                                      lambda *argumentos: peticiones.append(argumentos)):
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

    def test_todo_verde_con_la_lista_abre_la_peticion(self):
        _, avisos, peticiones = self.informar([resultado("linux"), resultado("windows")], True)
        self.assertEqual(avisos, [])
        self.assertEqual(len(peticiones), 1)
        self.assertEqual(peticiones[0][0], "b13368")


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
            with self.assertRaises(md.FalloDelMotorDiario):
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
                       "preparar", "compilar", "abrir_el_aviso", "abrir_la_peticion"]:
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
