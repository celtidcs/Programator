"""Pruebas de los textos para personas de la comprobación diaria del motor (motor_diario.py).

Fijan la forma de los textos que no fijan las pruebas de la lógica, y que cada fallo lleva el
texto de su función con nombre. No tocan la red ni GitHub, ni el disco fuera de una carpeta
temporal propia. Se lanzan desde la raíz
del repositorio con:

    python3 -m unittest discover -s herramientas/motor-diario -p "prueba_*.py"
"""

import argparse
import contextlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import motor_diario as md

PAQUETE = md.Paquete("llama-b1-bin-ubuntu-x64.tar.gz", "https://x/p", "a" * 64, 10)


class TextosDeLosFallos(unittest.TestCase):
    def test_la_compilacion_mal_nombrada_nombra_el_fichero_y_lo_leido(self):
        self.assertEqual(
            md.texto_compilacion_mal_nombrada("x12"),
            "«nightly-tag.txt» no nombra una compilación bNNNNN: «x12»",
        )

    def test_las_descargas_que_no_casan_dicen_lo_bajado_y_lo_esperado(self):
        self.assertEqual(
            md.texto_peso_distinto(PAQUETE, 11),
            "«llama-b1-bin-ubuntu-x64.tar.gz» pesa 11 bytes y se esperaban 10",
        )
        self.assertEqual(
            md.texto_huella_distinta(PAQUETE, "b" * 64),
            f"la huella de «llama-b1-bin-ubuntu-x64.tar.gz» es {'b' * 64} y se esperaba {'a' * 64}",
        )

    def test_faltan_demasiados_dice_cuantos_de_cuantos_el_umbral_y_cuales(self):
        self.assertEqual(
            md.texto_faltan_demasiados("arquitecturas", ["b", "c"], 3, "b7"),
            "faltan 2 de los 3 nombres de «arquitecturas» de b7 (más del 10 %): la extracción se "
            "da por rota. Faltan: b, c",
        )

    def test_gh_nombra_sus_dos_primeros_argumentos_y_git_el_primero(self):
        self.assertEqual(
            md.texto_fallo_de_gh(("issue", "list", "--state"), "sin red"),
            "gh issue list falló: sin red",
        )
        self.assertEqual(md.texto_fallo_de_git(("push", "origin"), "sin red"), "git push falló: sin red")

    def test_la_orden_sin_terminar_dice_el_programa_y_los_segundos(self):
        self.assertEqual(md.texto_orden_sin_terminar("cargo", 5), "«cargo» no terminó en 5 s")

    def test_la_lista_vacia_nombra_la_lista_y_dice_que_la_extraccion_esta_rota(self):
        self.assertEqual(
            md.texto_lista_vacia("pre_tokenizadores"),
            "la lista «pre_tokenizadores» que sale de las fuentes falta o está vacía: la extracción "
            "está rota",
        )

    def test_la_ruta_que_sale_de_su_carpeta_nombra_el_comprimido_y_la_ruta(self):
        self.assertEqual(
            md.texto_ruta_que_sale_de_su_carpeta("p.zip", "../fuera"),
            "«p.zip» trae una ruta que sale de su carpeta: «../fuera»",
        )

    def test_no_se_parte_dice_el_programa_el_codigo_y_su_salida(self):
        self.assertEqual(md.texto_no_se_parte(3, "sin disco"),
                         "llama-gguf-split no pudo partir el modelo (código 3): sin disco")

    def test_las_partes_que_no_casan_nombran_las_que_hay(self):
        self.assertEqual(
            md.texto_partes_que_no_casan(["m-00001-of-00003.gguf"]),
            "llama-gguf-split no dejó un modelo entero en varias partes: m-00001-of-00003.gguf",
        )
        self.assertEqual(
            md.texto_partes_que_no_casan([]),
            "llama-gguf-split no dejó un modelo entero en varias partes: ningún fichero",
        )

    def test_solo_el_partido_nombra_la_compilacion_y_los_sistemas(self):
        self.assertEqual(
            md.texto_falla_solo_el_partido("b7", ["linux", "windows"]),
            "**Falla solo el modelo partido** (linux, windows): con el modelo en un fichero la "
            "comprobación pasa, y con el mismo modelo partido en varios por llama-gguf-split no. "
            "Lo que hay que mirar es cómo carga b7 los modelos partidos.",
        )

    def test_un_paquete_roto_dice_que_llego_bien_el_tipo_del_fallo_y_su_causa(self):
        self.assertEqual(
            md.texto_no_se_descomprime("p.zip", EOFError("cortado")),
            "«p.zip» ha llegado entero y con la huella publicada, pero no se puede descomprimir: "
            "EOFError: cortado",
        )

    def test_la_direccion_que_no_esta_la_nombra_y_dice_que_corregir(self):
        self.assertEqual(
            md.texto_direccion_que_no_esta("https://x/y"),
            "no existe «https://x/y» (404). No es un corte de red: o aún no está publicado, o ha "
            "cambiado de sitio. Si sigue faltando, hay que corregir la dirección, que sale de lo que "
            "hay al principio de motor_diario.py",
        )

    def test_el_fallo_ajeno_lleva_su_tipo(self):
        self.assertEqual(md.texto_fallo_ajeno_en_el_registro(KeyError("tag_name")),
                         "motor-diario: KeyError: 'tag_name'")


class LosFallosLlevanSuTexto(unittest.TestCase):
    """Cada fallo sale con el texto de su función, sin añadir ni quitar nada."""

    def comprobar_fallo(self, funcion, argumentos, esperado):
        with self.assertRaises(md.FalloDelMotorDiario) as fallo:
            funcion(*argumentos)
        self.assertEqual(str(fallo.exception), esperado)

    def test_los_fallos_de_la_logica(self):
        casos = [
            (md.compilacion_de_la_estable, (" x12 ",), md.texto_compilacion_mal_nombrada("x12")),
            (md.huella_del_digest, ("md5:abc",), md.texto_paquete_sin_huella("md5:abc")),
            (md.huella_del_digest, ("sha256:zz",), md.texto_huella_que_no_es_sha256("sha256:zz")),
            (md.paquete_de, ({"assets": []}, "p.zip"), md.texto_publicacion_sin_el_paquete("p.zip")),
            (md.comprobar_descarga, (PAQUETE, "a" * 64, 11), md.texto_peso_distinto(PAQUETE, 11)),
            (md.comprobar_descarga, (PAQUETE, "b" * 64, 10),
             md.texto_huella_distinta(PAQUETE, "b" * 64)),
            (md.fecha_de_publicacion, ({"published_at": "ayer"},), md.texto_publicacion_sin_fecha("ayer")),
            (md.listas_leidas, ('arquitecturas = ["a"]\n',), md.texto_lista_vacia("pre_tokenizadores")),
        ]
        for funcion, argumentos, esperado in casos:
            with self.subTest(funcion=funcion.__name__, esperado=esperado):
                self.comprobar_fallo(funcion, argumentos, esperado)

    def test_faltan_demasiados_lleva_la_entrada_anterior_y_cuantos_habia(self):
        lista = '[[compilacion]]\nversion = "b7"\narquitecturas = ["a", "b", "c"]\n'
        leidas = {"arquitecturas": ["a"], "pre_tokenizadores": ["x"]}
        self.comprobar_fallo(md.nombres_que_faltan, (leidas, lista),
                             md.texto_faltan_demasiados("arquitecturas", ["b", "c"], 3, "b7"))


class MotivosDeLaConsulta(unittest.TestCase):
    def test_cada_motivo_sale_de_su_texto(self):
        aviso = [md.TITULO_DEL_AVISO.format(compilacion="b1")]
        casos = [
            ((set(), [], True), (True, md.texto_pedida_a_mano("b1"))),
            (({"b1"}, [], False), (False, md.texto_ya_en_la_lista("b1"))),
            (({"b1"}, [], True), (False, md.texto_ya_en_la_lista("b1"))),
            ((set(), aviso, False), (False, md.texto_con_el_aviso_abierto("b1"))),
            ((set(), [], False), (True, md.texto_compilacion_nueva("b1"))),
        ]
        for (versiones, titulos, a_mano), esperado in casos:
            with self.subTest(esperado=esperado):
                self.assertEqual(md.hay_que_comprobar("b1", versiones, titulos, a_mano), esperado)

    def test_la_compilacion_pedida_a_mano_lo_dice_en_la_estable_y_en_el_motivo(self):
        salidas = {}
        with tempfile.TemporaryDirectory() as carpeta:
            lista = Path(carpeta) / "compatibles.toml"
            lista.write_text("", encoding="utf-8")
            impreso = io.StringIO()
            with mock.patch.object(md, "LISTA_DE_COMPATIBLES", str(lista)), \
                    mock.patch.object(md, "abiertos", return_value=[]), \
                    mock.patch.object(md, "escribir_salida_del_flujo", salidas.update), \
                    contextlib.redirect_stdout(impreso):
                md.consultar(argparse.Namespace(compilacion="b1"))
        self.assertEqual(salidas, {"compilacion": "b1", "estable": "pedida a mano", "comprobar": "true"})
        self.assertEqual(impreso.getvalue(), "b1 pedida a mano\n")

    def test_los_motivos_dicen_la_compilacion_y_por_que(self):
        self.assertEqual(md.texto_pedida_a_mano("b1"), "b1 pedida a mano")
        self.assertEqual(md.texto_ya_en_la_lista("b1"), "b1 ya está en motor/compatibles.toml")
        self.assertEqual(md.texto_con_el_aviso_abierto("b1"), "b1 ya tiene su aviso abierto")
        self.assertEqual(md.texto_compilacion_nueva("b1"), "b1 es nueva")


class TextosDelRegistroYDeGitHub(unittest.TestCase):
    def test_la_salida_con_el_fallo_lo_anade_con_su_tipo(self):
        fallo = md.FalloDelMotorDiario("no hay red")
        self.assertEqual(md.texto_salida_con_el_fallo("tabla", fallo),
                         "tabla\nFalloDelMotorDiario: no hay red")

    def test_sin_salida_previa_el_fallo_no_empieza_por_un_salto(self):
        self.assertEqual(md.texto_salida_con_el_fallo("", KeyError("x")), "KeyError: 'x'")

    def test_la_etapa_el_registro_y_la_salida_del_flujo(self):
        self.assertEqual(md.texto_etapa_y_codigo("compilar", None), "etapa: compilar, código: None")
        self.assertEqual(md.texto_fallo_en_el_registro(md.FalloDelMotorDiario("x")), "motor-diario: x")
        self.assertEqual(md.linea_de_salida_del_flujo("comprobar", "true"), "comprobar=true")

    def test_el_aviso_sin_la_lista_dice_que_pasa_y_que_falta_la_lista(self):
        self.assertEqual(md.TITULO_DEL_AVISO_SIN_LA_LISTA.format(compilacion="b1"),
                         "llama.cpp b1 pasa, pero no llegó la lista nueva")
        cuerpo = md.cuerpo_del_aviso_sin_la_lista("b1", "v1", [], "https://e/1")
        self.assertTrue(cuerpo.startswith(
            "La comprobación diaria del motor ha probado Programator con llama.cpp b1 (la "
            "compilación de la estable v1) en Linux y en Windows, con CPU, y pasa, pero no ha "
            "llegado la lista nueva (el artefacto `compatibles.toml` del trabajo de Linux), así que "
            "no se puede abrir la petición que la añade a `motor/compatibles.toml`. No es un fallo "
            "de b1: la próxima ejecución la vuelve a probar; también se puede lanzar el flujo a "
            "mano con esa compilación.\n\nEjecución: https://e/1\n\n"), cuerpo)

    def test_el_commit_lleva_el_titulo_tras_motor(self):
        self.assertEqual(md.mensaje_del_commit("llama.cpp b1 comprobado"), "motor: llama.cpp b1 comprobado")

    def test_la_direccion_de_la_ejecucion_sale_de_las_tres_variables(self):
        entorno = {"GITHUB_SERVER_URL": "https://github.com", "GITHUB_REPOSITORY": "o/r",
                   "GITHUB_RUN_ID": "7"}
        self.assertEqual(md.direccion_de_la_ejecucion(entorno), "https://github.com/o/r/actions/runs/7")

    def test_la_direccion_de_la_ejecucion_sin_variables_las_deja_vacias(self):
        self.assertEqual(md.direccion_de_la_ejecucion({}), "//actions/runs/")


if __name__ == "__main__":
    unittest.main()
