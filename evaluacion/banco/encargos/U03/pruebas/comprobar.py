"""Pruebas que el modelo no ve, sobre su cuota.py.

Uso: python3 comprobar.py <nombre> <semilla>. Cada prueba escribe lo que observa de la entrega en
una línea «OBSERVADO <nombre>: <lo observado>», y termina con 0; con 2 si el nombre no existe. Aquí
no se decide si pasa: Programator lanza antes estas mismas pruebas, con la misma semilla, sobre la
entrega de referencia, y compara lo que observan las dos. La semilla la elige él al azar en cada
pasada, y de ella salen los préstamos: lo observado no se puede adivinar sin resolver el encargo.
Las cuotas se escriben con dos decimales. Cada rechazo va detrás de una cuota que sí se calcula,
para que una entrega que lo rechaza todo no lo pase.
"""

import random
import sys

from cuota import cuota_mensual


AZAR = random.Random(int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2].isdigit() else 0)


def capital():
    return AZAR.randint(100, 50_000_000) / 100


def interes():
    return AZAR.randint(1, 2000) / 100


def meses():
    """Un plazo de 2 meses en adelante: con uno solo, el interés simple da la misma cuota que el
    compuesto, y una entrega que lo confunda observaría lo mismo que la referencia."""
    return AZAR.randint(2, 480)


def prestamo():
    """Un préstamo al azar. Cada prueba escribe la cuota de dos: la de uno solo se acertaría a ciegas
    una vez de cada cientos de miles, porque las cuotas pequeñas se repiten."""
    return capital(), interes(), meses()


def hipoteca():
    return AZAR.randint(50_000, 900_000), AZAR.randint(50, 600) / 100, 360


def cuotas(*casos):
    return ", ".join(f"{cuota_mensual(*argumentos):.2f}" for argumentos in casos)


def lo_que_lanza(argumentos):
    """El tipo de lo que lanza la entrega con esos argumentos; un ValueError propio cuenta como
    ValueError, como en un «except ValueError»."""
    try:
        cuota_mensual(*argumentos)
    except ValueError:
        return "ValueError"
    except Exception as otra:
        return type(otra).__name__
    return "nada"


def rechaza(*casos):
    antes = cuotas(prestamo(), prestamo())
    return antes + "; " + ", ".join(lo_que_lanza(argumentos) for argumentos in casos)


PRUEBAS = {
    "el_valor_del_enunciado": lambda: cuotas(
        (10000, 5, 12), prestamo(), prestamo()
    ),
    "una_hipoteca_a_treinta_anos": lambda: cuotas(hipoteca(), hipoteca()),
    "sin_intereses": lambda: cuotas(
        (capital(), 0, meses()), (capital(), 0, meses())
    ),
    "interes_con_decimales": lambda: cuotas(
        (capital(), interes() + 0.005, meses()), (capital(), interes() + 0.005, meses())
    ),
    "un_solo_mes": lambda: cuotas((capital(), interes(), 1)),
    "rechaza_capital_no_positivo": lambda: rechaza(
        (0, interes(), 12), (-capital(), interes(), AZAR.randint(1, 480))
    ),
    "rechaza_meses_no_positivos": lambda: rechaza(
        (capital(), interes(), 0), (capital(), interes(), -AZAR.randint(1, 480))
    ),
    "rechaza_interes_negativo": lambda: rechaza(
        (capital(), -AZAR.randint(1, 2000) / 100, AZAR.randint(1, 480))
    ),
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
