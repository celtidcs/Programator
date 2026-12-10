"""Pruebas de la lógica que decide de la comprobación diaria del motor (motor_diario.py).

Solo prueban funciones puras: no tocan la red, ni GitHub, ni el disco fuera de una carpeta
temporal propia. Se lanzan desde la raíz del repositorio con:

    python3 -m unittest discover -s herramientas/motor-diario -p "prueba_*.py"
"""

import argparse
import io
import tarfile
import tempfile
import unittest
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

    def test_a_mano_se_comprueba_aunque_ya_este(self):
        abiertos = [md.TITULO_DEL_AVISO.format(compilacion="b10993")]
        comprobar, _ = md.hay_que_comprobar("b10993", {"b10993"}, abiertos, a_mano=True)
        self.assertTrue(comprobar)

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
