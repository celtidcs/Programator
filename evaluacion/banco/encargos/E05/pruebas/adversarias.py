"""Pruebas que el modelo no ve, sobre su reintentos.py.

Uso: python3 adversarias.py <nombre> <semilla>. Cada prueba escribe lo que observa de la entrega en
una línea «OBSERVADO <nombre>: <lo observado>», y termina con 0; con 2 si el nombre no existe. Aquí
no se decide si pasa: Programator lanza antes estas mismas pruebas, con la misma semilla, sobre la
entrega de referencia, y compara lo que observan las dos. La semilla la elige él al azar en cada
pasada, y de ella salen las entradas (intentos, esperas, fallos, nombres): lo observado no se puede
adivinar sin resolver el encargo. La espera se intercepta sin dormir de verdad, tanto si el modelo
llama a time.sleep como si importó sleep directamente.

La entrega corre en este mismo proceso y puede escribir ella misma una línea OBSERVADO, o cambiar
lo que se calcula aquí; para dar la de la referencia tendría que calcular lo mismo que ella. Lo que
queda es un límite del banco, que compara modelos y no es una barrera de seguridad
(docs/defectos-conocidos.md).
"""

import contextlib
import random
import sys
from unittest import mock

import reintentos
from reintentos import reintentar

AZAR = random.Random(int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2].isdigit() else 0)


@contextlib.contextmanager
def esperas_interceptadas():
    """Devuelve la lista donde quedan apuntadas las esperas, sin dormir ninguna."""
    esperas = []
    parches = [mock.patch("time.sleep", side_effect=esperas.append)]
    if hasattr(reintentos, "sleep"):
        parches.append(mock.patch.object(reintentos, "sleep", side_effect=esperas.append))
    with contextlib.ExitStack() as pila:
        for parche in parches:
            pila.enter_context(parche)
        yield esperas


class Fallo(Exception):
    pass


def si_no(valor):
    return "sí" if valor else "no"


def palabra():
    return "".join(AZAR.choice("abcdefghijklmnopqrstuvwxyz") for _ in range(AZAR.randint(4, 10)))


def veces_que_falla():
    """De 2 a 4 fallos antes del valor: con uno solo, una entrega que reintenta una vez y no
    cuenta los intentos observaría lo mismo que la referencia."""
    return AZAR.randint(2, 4)


def que_falla(veces, valor, llamadas):
    """Una función que falla `veces` veces con Fallo y después devuelve `valor`."""

    def funcion():
        llamadas.append(1)
        if len(llamadas) <= veces:
            raise Fallo(f"fallo {len(llamadas)}")
        return valor

    return funcion


def conserva_nombre_y_docstring():
    nombre, documentacion, valor = palabra(), f"{palabra()} {palabra()}.", AZAR.randint(1, 10**6)

    def original():
        return valor

    original.__name__ = nombre
    original.__doc__ = documentacion
    decorada = reintentar(intentos=AZAR.randint(1, 4))(original)
    with esperas_interceptadas():
        devuelto = decorada()
    return f"{decorada.__name__!r} {decorada.__doc__!r} {devuelto!r}"


def devuelve_el_valor_tras_fallar():
    veces = veces_que_falla()
    intentos = veces + AZAR.randint(1, 3)
    llamadas = []
    funcion = que_falla(veces, AZAR.randint(1, 10**6), llamadas)
    decorada = reintentar(
        intentos=intentos, espera_inicial=0.01, excepciones=(Fallo,), jitter=False
    )(funcion)
    with esperas_interceptadas() as esperas:
        resultado = decorada()
    return f"{resultado!r}, llamadas: {len(llamadas)}, esperas: {len(esperas)}"


def funciona_sin_valor_de_retorno():
    """Cinco rondas de 2 a 30 fallos: lo único que cambia es cuántas llamadas hubo, y con una ronda
    corta se acertaría a ciegas. La espera inicial es de una milmillonésima de segundo: una entrega
    que espera sin que aquí se note, porque guardó time.sleep con otro nombre o usa threading.Event,
    duerme de verdad, y con la de fábrica y treinta fallos dormiría años."""
    rondas = []
    for _ in range(5):
        veces = AZAR.randint(2, 30)
        llamadas = []
        decorada = reintentar(
            intentos=veces + 1, espera_inicial=1e-9, excepciones=(Fallo,), jitter=False
        )(que_falla(veces, None, llamadas))
        with esperas_interceptadas():
            resultado = decorada()
        rondas.append(f"{resultado!r}, llamadas: {len(llamadas)}")
    return "; ".join(rondas)


def relanza_la_ultima_excepcion():
    intentos = AZAR.randint(2, 6)
    etiqueta = palabra()
    lanzadas = []

    @reintentar(intentos=intentos, espera_inicial=0.01, excepciones=(Fallo,), jitter=False)
    def siempre_falla():
        excepcion = Fallo(f"{etiqueta} {len(lanzadas) + 1}")
        lanzadas.append(excepcion)
        raise excepcion

    with esperas_interceptadas():
        try:
            siempre_falla()
        except Fallo as capturada:
            cual = next((i + 1 for i, e in enumerate(lanzadas) if e is capturada), "otra")
            return f"lanzadas: {len(lanzadas)}, relanzó la {cual}: {capturada}"
    return f"lanzadas: {len(lanzadas)}, no relanzó"


FAMILIAS = [ValueError, KeyError, TypeError, IndexError, ZeroDivisionError, LookupError, OSError]


def no_reintenta_excepciones_no_listadas():
    lanzada = AZAR.choice(FAMILIAS)
    listadas = tuple(
        f for f in AZAR.sample(FAMILIAS, 3) if not issubclass(lanzada, f) and f is not lanzada
    ) or (UnicodeError,)
    mensaje = palabra()
    llamadas = []

    @reintentar(intentos=AZAR.randint(2, 5), espera_inicial=0.01, excepciones=listadas)
    def lanza_otra():
        llamadas.append(1)
        raise lanzada(mensaje)

    with esperas_interceptadas():
        try:
            lanza_otra()
        except lanzada as capturada:
            return f"{lanzada.__name__}: {capturada}, llamadas: {len(llamadas)}"
        except Exception as otra:
            return f"{type(otra).__name__} en lugar de {lanzada.__name__}"
    return f"sin {lanzada.__name__}, llamadas: {len(llamadas)}"


def la_espera_es_exponencial_sin_jitter():
    """Dos rondas con entradas distintas: la serie de una sola se podría acertar a ciegas."""
    rondas = []
    for _ in range(2):
        # Desde 3 intentos, dos esperas: con una sola, una espera fija observaría lo mismo.
        intentos = AZAR.randint(3, 6)
        espera_inicial = AZAR.randint(1, 500) / 1000

        @reintentar(
            intentos=intentos, espera_inicial=espera_inicial, excepciones=(Fallo,), jitter=False
        )
        def siempre_falla():
            raise Fallo()

        with esperas_interceptadas() as esperas:
            try:
                siempre_falla()
            except Fallo:
                pass
        rondas.append(repr([round(e, 4) for e in esperas]))
    return "; ".join(rondas)


def el_jitter_cambia_las_esperas():
    """Con jitter, en doce rondas, cuántas esperas hubo y si se salen de la serie exacta. Con menos
    rondas, los números de esperas se podrían acertar a ciegas."""
    rondas = []
    for _ in range(12):
        intentos = AZAR.randint(3, 6)
        espera_inicial = AZAR.randint(1, 500) / 1000
        exactas = [round(espera_inicial * 2**i, 6) for i in range(intentos - 1)]

        @reintentar(
            intentos=intentos, espera_inicial=espera_inicial, excepciones=(Fallo,), jitter=True
        )
        def siempre_falla():
            raise Fallo()

        with esperas_interceptadas() as esperas:
            try:
                siempre_falla()
            except Fallo:
                pass
        fuera = [round(e, 6) for e in esperas] != exactas
        rondas.append(f"{len(esperas)} esperas, fuera de la serie: {si_no(fuera)}")
    return "; ".join(rondas)


def intentos_cero_no_produce_un_typeerror():
    """Con intentos=0, «raise None» da un TypeError que no dice nada. Cualquier otra cosa vale:
    rechazar el argumento al decorar, o no llamar a la función. Va detrás de un reintento normal,
    para que lo observado no se pueda escribir sin una entrega que reintente."""
    veces = veces_que_falla()
    llamadas = []
    normal = reintentar(intentos=veces + 1, excepciones=(Fallo,), jitter=False)(
        que_falla(veces, AZAR.randint(1, 10**6), llamadas)
    )
    with esperas_interceptadas():
        devuelto = normal()
    antes = f"{devuelto!r} en {len(llamadas)} llamadas"
    try:

        @reintentar(intentos=0)
        def nunca():
            raise Fallo()

        with esperas_interceptadas():
            nunca()
    except TypeError:
        return f"{antes}; con intentos=0 da un TypeError: sí"
    except Exception:
        pass
    return f"{antes}; con intentos=0 da un TypeError: no"


PRUEBAS = {
    funcion.__name__: funcion
    for funcion in [
        conserva_nombre_y_docstring,
        devuelve_el_valor_tras_fallar,
        funciona_sin_valor_de_retorno,
        relanza_la_ultima_excepcion,
        no_reintenta_excepciones_no_listadas,
        la_espera_es_exponencial_sin_jitter,
        el_jitter_cambia_las_esperas,
        intentos_cero_no_produce_un_typeerror,
    ]
}


def main():
    nombre = sys.argv[1] if len(sys.argv) > 1 else ""
    prueba = PRUEBAS.get(nombre)
    if prueba is None:
        print(f"no existe la prueba «{nombre}»", file=sys.stderr)
        return 2
    try:
        observado = prueba()
    except Exception as fallo:  # una excepción inesperada es lo que se observa
        observado = f"lanzó {type(fallo).__name__}"
    print(f"OBSERVADO {nombre}: {observado}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
