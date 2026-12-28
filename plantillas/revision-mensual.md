# La revisión mensual de modelos

Este es el procedimiento que sigue, una vez al mes, el agente que dirige la revisión (cualquiera
cuya identidad esté en `[revision] identidades_que_ordenan`: Claude, Codex, Gemini u otro), para
buscar modelos locales mejores que los que hay, medirlos con el banco y quedarse con los que
ganen. **Lo hacéis entre Programator y tú, sin pedirle nada a quien usa Programator**: esa
persona os abre a los dos en la carpeta donde está instalado Programator, te pide la revisión y
al final lee tu informe. Tiene que ser esa carpeta: ahí están los modelos, el banco, las
revisiones y el `programator.toml` que vas a leer. Pedida desde otro proyecto, Programator no
hace nada y contesta con la carpeta adonde ir. Las decisiones salen de las reglas de
puntuación, no de su permiso.

## Quién hace qué

- **Programator** hace lo mecánico: busca en Hugging Face, descarga, suelta su motor para pasar el
  banco, comprueba las tandas, anota el registro, aplica la regla, retira y cambia el modelo por
  defecto. Lo hace su código, no su modelo local, que no ve nada de esto.
- **Tú** pones el juicio: qué candidatos se prueban, las notas de las rúbricas y el informe.

Se lo pides por el canal, con encargos en tu buzón de `.gestor/canal/` dirigidos a Programator. La
primera línea tras «Para Programator:» es el pedido; Programator contesta en su buzón con lo que hizo y con el
paso siguiente. Tu identidad, la de la primera línea de tu buzón (`# Bandeja de Claude 1`), tiene
que estar en `[revision] identidades_que_ordenan` de `programator.toml`; si no, o si tu buzón no
lleva esa línea, Programator contesta que no puedes pedirlo. Con Gestor Agentes tu buzón ya la
trae; sin él, escríbela tú como primera línea antes del primer encargo.

```
Para Programator:
revisión: buscar
```

## 1. Buscar

Pide `revisión: buscar`. Antes de buscar, Programator repone los modelos del registro que faltan
en `modelos/` y siguen siendo útiles (ganarían alguna característica, o son el modelo por defecto):
los baja del repositorio del que salieron, con su nombre del registro, y comprueba la huella. Los
que faltan y ya no ganarían nada los saca del registro (retirados, con sus cifras). Después deja en
`revisiones/AAAA-MM/`:

- `candidatos.md`, para leer: primero «Modelos del registro que faltaban», si faltaba alguno; luego
  los candidatos con su tamaño, licencia, fecha y descargas, y los descartados agrupados por motivo;
- `candidatos.toml`, con los nombres exactos que se pueden pedir;
- `respuestas/`, con lo que contestó Hugging Face.

Si la respuesta trae el bloque «Reposición:», míralo antes de elegir:

- **sin reponer**: no se pudo bajar, y dice por qué. Si es porque no se sabe de dónde salió, o
  porque el repositorio ya no tiene el fichero o lo ha cambiado, la revisión no lo puede arreglar:
  cuéntalo en el informe a quien usa Programator (puede dejar el fichero a mano en `modelos/`, todos
  si está partido, o retirarlo con `--retirar-modelo`). Si es un fallo de red o de disco, vuelve a
  pedir `revisión: buscar` más tarde;
- **sin decidir**: faltan y no tienen cifras que se comparen; ni se reponen ni se retiran. Dilo en
  el informe. Si es porque ha cambiado el fichero de otro modelo por cuyas notas se retirarían, la
  respuesta dice cuál es y cómo medirlo.

## 2. Elegir qué se prueba

Lee `candidatos.md` y elige como mucho `[revision] candidatos_por_revision` (por defecto 3). Cada
uno son unas dos horas de GPU, así que elige con criterio:

- uno por repositorio, en la cuantización que mejor quepa (Q4_K_M o Q5_K_M antes que Q8_0);
- antes un modelo distinto de los que ya hay que otra variante del mismo;
- fuera lo que `llama-server` no carga, lo que la licencia no deja usar, lo que sube alguien de
  poca confianza y los modelos modificados para quitarles salvaguardas;
- si dudas de uno, déjalo para la siguiente revisión: no se pierde, la búsqueda lo vuelve a dar.

Puedes buscar en internet para decidir. Anota por qué eliges cada uno: va en el informe.

## 3. Probar

Pídelos, uno por línea con el repositorio y el fichero exactos de `candidatos.toml`, en lugar de `<repositorio>` y `<fichero>`:

```
Para Programator:
revisión: probar
<repositorio> <fichero>
```

Un modelo partido en varios ficheros (`…-00001-of-00003.gguf`) es un solo candidato: pide el
fichero de su primera parte, que es el que da `candidatos.toml`, y se descargan todas.

Por cada uno, Programator lo descarga (o lo encuentra ya descargado, con su huella comprobada),
suelta su motor, pasa el banco y comprueba la tanda en este mismo equipo, con las pruebas ocultas
de `[comprobacion_local]` de `banco/banco.toml`. Van encendidas por defecto, también sin esa
sección, y solo se apagan con `activa = false`. Si las pruebas ocultas de un encargo de código no
dan nota (apagadas, o sin poder ejecutarse) y el encargo trae `rubrica.md`, su código pasa a
`rubricas/` para que lo puntúes por rúbrica (punto 4); sin `rubrica.md`, queda «no evaluado» y el
motivo lo dice. Si la comprobación falla, las pasadas quedan guardadas y se comprueban al cerrar.
Mientras tanto, su latido dice qué candidato está probando. Su motor vuelve a arrancar con el siguiente encargo normal.

Al terminar publica cómo quedó cada candidato y la lista de rúbricas que te toca puntuar.

## 4. Puntuar las rúbricas

En cada tanda, `banco/resultados/<tanda>/rubricas/`. Lee cada respuesta entera antes de poner la
nota, escríbela en su línea `Nota:` y deja los motivos en `rubricas/motivos-de-las-notas.md` de esa
tanda. No inventes una nota para cerrar antes: una rúbrica sin nota detiene el cierre, y es lo
correcto.

Algunas fichas traen código en vez de una respuesta: son encargos de código cuyas pruebas ocultas
no dieron nota (apagadas, o sin poder ejecutarse). Puntúalas **leyendo el código, sin ejecutarlo**,
con la rúbrica que llevan debajo. Esa nota no es comparable con la de las pruebas, y Programator
lo tiene en cuenta al cerrar (punto 5): no hace falta que compares tú.

## 5. Cerrar

Pide `revisión: cerrar`. Programator:

1. vuelve a intentar una vez las tandas que quedaron sin comprobar;
2. si queda alguna rúbrica sin nota, no hace nada más y te dice cuáles faltan;
3. rehace los informes de las tandas y las anota en el registro;
4. aplica la regla: en cada una de las nueve características (las seis clases de encargo y las
   tres familias) gana un modelo, con el desempate de siempre (inventados, velocidad, tamaño). **Se
   queda todo el que gane alguna; se retira el que no gane ninguna**: se anota en el registro con
   sus cifras y su motivo, y se borra su fichero, o todas sus partes. Si el fichero ha cambiado
   desde que se midió, no se borra ni se anota, y lo dice: mide el de ahora o pregunta si sobra. Si
   el que ha cambiado es el modelo por defecto, el que lo sustituiría o uno de los que ganan, no
   cambia ni retira nada por sus notas y dice cuál es: mídelo y vuelve a pedir el cierre. Para
   comprobarlo lee esos ficheros enteros, y puede tardar. El
   que no se haya podido comparar en alguna no se retira: sale en «Modelos sin decidir» de
   `propuesta.md`, con el motivo;
5. si el modelo por defecto (`[motor] modelo`) no gana ninguna y hay quien lo sustituya, cambia
   `programator.toml` al sustituto, conservando los comentarios, y retira el viejo;
6. si el modelo por defecto falta en `modelos/` y no se pudo reponer, cambia `programator.toml` al
   presente que más gana; el que faltaba sigue en el registro, para reponerlo en la siguiente
   revisión. Si no gana nadie, porque las notas no se pueden comparar, pone uno provisional, lo
   dice y no retira ninguno. Si no falta, sino que está en otra carpeta y en la de modelos no hay
   otro con su nombre, no lo compara ni lo cambia.
   Si el único que queda solo tiene notas de una tanda cortada, no cambia el modelo y pide medirlo.
   Cuéntalo en el informe;
7. saca del registro los modelos que faltan y que las tandas nuevas dejan sin ganar nada, y nombra
   los útiles que siguen faltando.

Las cifras que dependen de encargos de código (la familia de oficio, la de uso y la clase de la
función acotada) solo se comparan entre modelos cuyo código se puntuó igual, encargo a encargo:
ejecutando las pruebas ocultas o leyéndolo con la rúbrica. El que se puntuó de otra forma, o del que
no se sabe, se queda fuera y los demás se comparan. Si es el modelo por defecto, o no hay dos que se
puedan comparar, esas cifras **se dejan fuera** de la comparación y de la regla, y `propuesta.md` dice
cuáles y por qué en «Cifras que no se comparan». Tampoco se comparan las notas que salen de otros encargos (un banco más corto, un
lenguaje sin instalar): esos modelos se quedan fuera, ni ganan ni se retiran, y `propuesta.md` dice
qué les falta en «Modelos que se quedan fuera de la comparación». Si sin unas ni otras no queda nada
que comparar, no se retira ni se sustituye nada, y la propuesta lo dice. Cuéntalo en el informe: para
decidir, mide los modelos que nombra la respuesta (también están en «Modelos sin decidir» de
`propuesta.md`), como dice de cada uno. Los demás no hace falta medirlos otra vez.

Publica qué se queda, qué se retiró y si cambió el modelo por defecto. La propuesta con todas las
cifras queda en `revisiones/AAAA-MM/propuesta.md`.

## 6. El informe para quien usa Programator

Escríbelo en `revisiones/AAAA-MM/informe.md` y resúmelo en tu buzón. Lleva:

- qué se buscó y cuántos candidatos salieron;
- cuáles probaste y por qué esos;
- la tabla de quién gana cada característica, de `propuesta.md`;
- qué se quedó, qué se retiró y si cambió el modelo por defecto;
- lo que conviene saber de cada modelo nuevo y que la tabla no dice (por ejemplo, que se inventa
  APIs que no existen), sacado de los motivos de tus notas;
- lo que no salió bien: candidatos que no se descargaron o no cargaron, tandas sin comprobar;
- los modelos del registro que faltaban: cuáles se repusieron, cuáles no y por qué, y cuáles
  salieron del registro.

Es lo único que lee quien usa Programator. Que diga claro si hay un modelo nuevo disponible.

## Si algo se corta

Cada paso deja su rastro en el canal y en `revisiones/AAAA-MM/probados.toml`, así que una revisión
cortada a medias se retoma leyendo los dos: lo descargado sigue, una descarga interrumpida se
reanuda, y una tanda a medias se repite entera. Volver a pedir `revisión: probar` con un candidato
ya probado lo prueba otra vez.

## Las mismas piezas, a mano

Programator conserva las órdenes de terminal que hacen cada paso, para usarlas sueltas:
`--revision-buscar`, `--descargar-modelo <repositorio> <fichero>`, `--banco banco --modelo
"<fichero>"`, `--banco-comprobar`, `--banco-informe`,
`--registro-anotar`, `--revision-proponer` y `--retirar-modelo <fichero>`. Las explica
`programator --ayuda`. De un modelo partido, `<fichero>` es el de su primera parte.
