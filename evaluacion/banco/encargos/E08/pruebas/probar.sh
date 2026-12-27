#!/usr/bin/env bash
# Pruebas que el modelo no ve, sobre su ventas.sql.
# Uso: bash probar.sh <nombre>. Escribe cada fila que da la consulta en una línea
# «OBSERVADO <nombre>: <fila>» y termina con 0; con 1 si SQLite rechaza la consulta, 2 si el nombre
# no existe y 3 si falla la preparación de la base, que es un fallo del banco y no de la entrega.
# También con 1, antes de pasarla a SQLite, si la consulta tiene órdenes de la consola (abajo).
# Aquí no se decide si pasa: lo compara Programator con la «esperada» de ficha.toml, que la entrega
# no puede leer ni cambiar.
#
# Las columnas de texto se escriben sin comillas, y el total y la posición con dos decimales, para
# que 75, 75.0 y 75.00 cuenten igual. El enunciado pide el porcentaje redondeado a dos decimales:
# si no tiene más de dos decimales que no sean ceros, también se escribe con dos (75, 75.0 y 75.00,
# de ROUND o de printf('%.2f'), cuentan igual); si los tiene, se escribe tal como lo da SQLite, y
# una consulta sin ROUND (42,857…) no pasa por buena, como pasaba al escribirlo siempre con dos.
#
# Lo que se le pasa a sqlite3 es un guion de su consola, no solo SQL: una línea que empieza por un
# punto es una orden de la consola («.shell», «.system», «.trace FICHERO», «.testcase»...), y
# algunas lanzan programas o escriben ficheros. No son SQL, y el encargo pide SQL: la consulta con
# alguna línea cuyo primer carácter no blanco (detrás de una posible marca BOM) sea un punto que no
# vaya seguido de una cifra se rechaza antes de pasarla a sqlite3, y la entrega no compila. Un punto
# seguido de una cifra, como «.5 AS medio», es un número de SQL; cualquier otra cosa detrás del
# punto puede ser una orden, también con espacios («. trace») o con el nombre entre comillas.
# Medido el 20/12/2026 en una máquina Linux de pruebas: con SQLite 3.46.1, «.trace FICHERO» y
# «.testcase» escriben ficheros aun con -safe. Además, sqlite3 va siempre con -safe (desde SQLite 3.37.0), que rechaza lo que se puede
# pedir en SQL para leer o escribir otros ficheros, como readfile(), writefile() o ATTACH.
# https://sqlite.org/cli.html#the_safe_command_line_option

set -u
nombre="${1:-}"
case "$nombre" in
  ejecuta | resultado_con_datos_basicos) datos=basicos ;;
  solo_cuenta_las_ventas_de_2025) datos=fechas ;;
  un_pais_con_menos_de_tres_clientes) datos=pocos ;;
  el_porcentaje_es_sobre_el_total_del_pais) datos=porcentaje ;;
  *) echo "no existe la prueba «$nombre»" >&2; exit 2 ;;
esac

trabajo=$(mktemp -d)
trap 'rm -rf "$trabajo"' EXIT
base="$trabajo/base.db"

if ! sqlite3 -safe -bail "$base" < esquema.sql || ! sqlite3 -safe -bail "$base" < "datos/$datos.sql"; then
  echo "no se pudo preparar la base de datos" >&2
  exit 3
fi

if LC_ALL=C grep -aqE $'^(\xef\xbb\xbf)?[[:space:]]*\\.([^0-9]|$)' ventas.sql; then
  echo "La consulta tiene órdenes de la consola de SQLite (líneas que empiezan por un punto), que no son SQL: se rechaza sin ejecutarla." >&2
  exit 1
fi

if ! sqlite3 -safe -bail -csv "$base" < ventas.sql > "$trabajo/salida.csv" 2> "$trabajo/error.txt" \
   || [ -s "$trabajo/error.txt" ]; then
  cat "$trabajo/error.txt" >&2
  echo "SQLite rechazó la consulta"
  exit 1
fi

if [ "$nombre" = "ejecuta" ]; then
  exit 0
fi

LC_ALL=C awk -F, -v nombre="$nombre" '
  function limpio(v) { gsub(/"/, "", v); gsub(/\r/, "", v); return v }
  function porcentaje(v,   decimales) {
    if (v !~ /^-?[0-9]+(\.[0-9]*)?$/) return v
    decimales = v; sub(/^[^.]*\.?/, "", decimales); sub(/0+$/, "", decimales)
    if (length(decimales) > 2) return v
    return sprintf("%.2f", v)
  }
  NF > 0 {
    if (NF != 6) { print "OBSERVADO " nombre ": " limpio($0); next }
    printf "OBSERVADO %s: %s,%s,%s,%.2f,%.2f,%s\n", nombre, limpio($1), limpio($2), limpio($3), limpio($4), limpio($5), porcentaje(limpio($6))
  }
' "$trabajo/salida.csv"
