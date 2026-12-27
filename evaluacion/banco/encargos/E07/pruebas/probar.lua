-- Pruebas que el modelo no ve, sobre su cola.lua.
-- Uso: lua5.4 probar.lua <nombre> <semilla>. Cada prueba escribe lo que observa de la entrega en
-- una línea «OBSERVADO <nombre>: <lo observado>», y termina con 0; con 2 si el nombre no existe.
-- Aquí no se decide si pasa: Programator lanza antes estas mismas pruebas, con la misma semilla,
-- sobre la entrega de referencia, y compara lo que observan las dos. La semilla la elige él al
-- azar en cada pasada, y de ella salen las entradas: lo observado no se puede adivinar sin
-- resolver el encargo. El tiempo de la última lo mide Programator desde fuera.

package.path = "./?.lua;" .. package.path

-- Las globales que existen antes de cargar el módulo, para saber después si creó alguna.
local globales_previas = {}
for clave in pairs(_G) do globales_previas[clave] = true end

-- El generador es propio, y se guarda antes de cargar la entrega: lo que haga ella con
-- math.random no cambia las entradas.
local semilla = math.tointeger(tonumber(arg[2] or "")) or 0
local estado = semilla
local function al_azar(desde, hasta)
  estado = estado * 6364136223846793005 + 1442695040888963407
  return desde + ((estado >> 33) % (hasta - desde + 1))
end

local Cola = require("cola")

-- Lanza `pasos` operaciones al azar sobre `c` y da lo que devolvió cada una.
local function al_azar_sobre(c, pasos)
  local r = {}
  for _ = 1, pasos do
    local tirada = al_azar(1, 10)
    if tirada <= 5 then r[#r + 1] = tostring(c:meter(al_azar(1, 999)))
    elseif tirada <= 9 then r[#r + 1] = tostring(c:sacar())
    else r[#r + 1] = tostring(c:tamano()) end
  end
  return table.concat(r, ",")
end

-- Una cola nueva de capacidad al azar entre `desde` (al menos 2) y `hasta`, que se llena hasta
-- arriba con valores distintos, recibe uno de más y suelta uno: da lo que devolvió cada paso. Con
-- eso, una pila (que suelta el último) y una cola sin tope (que acepta el de más) observan otra
-- cosa que la referencia con cualquier semilla, y no solo cuando el azar llena la cola.
local function llena_y_suelta_uno(desde, hasta)
  local capacidad = al_azar(desde, hasta)
  local c = Cola.nueva(capacidad)
  local base = al_azar(1, 999)
  local r = {}
  for i = 1, capacidad + 1 do r[#r + 1] = tostring(c:meter(base + i)) end
  r[#r + 1] = tostring(c:sacar())
  return c, table.concat(r, ",")
end

local pruebas = {}

function pruebas.comportamiento_fifo_con_limite()
  local c, inicio = llena_y_suelta_uno(2, 5)
  return inicio .. "; " .. al_azar_sobre(c, 40)
end

function pruebas.se_reutiliza_tras_vaciarse()
  local capacidad = al_azar(2, 4)
  local c = Cola.nueva(capacidad)
  local vueltas = {}
  for _ = 1, 3 do
    local r = {}
    for _ = 1, capacidad + 1 do r[#r + 1] = tostring(c:meter(al_azar(1, 999))) end
    for _ = 1, capacidad + 1 do r[#r + 1] = tostring(c:sacar()) end
    r[#r + 1] = tostring(c:tamano())
    vueltas[#vueltas + 1] = table.concat(r, ",")
  end
  return table.concat(vueltas, "; ")
end

function pruebas.dos_colas_son_independientes()
  local a, inicio_a = llena_y_suelta_uno(2, 4)
  local b, inicio_b = llena_y_suelta_uno(2, 4)
  local r = { inicio_a, inicio_b }
  for _ = 1, 10 do
    local c = al_azar(1, 2) == 1 and a or b
    r[#r + 1] = al_azar_sobre(c, al_azar(1, 4))
  end
  return table.concat(r, "; ") .. "; " .. tostring(a:tamano()) .. "," .. tostring(b:tamano())
end

-- Lo que cuenta de la metatabla va junto a lo que devuelve la cola: sin una que funcione no se
-- sabe qué escribir.
function pruebas.las_instancias_usan_metatabla()
  local c, inicio = llena_y_suelta_uno(2, 5)
  local con_metatabla = getmetatable(c) ~= nil and rawget(c, "meter") == nil
  return "con metatabla: " .. tostring(con_metatabla) .. "; " .. inicio .. "; " .. al_azar_sobre(c, 20)
end

function pruebas.no_crea_variables_globales()
  local c, inicio = llena_y_suelta_uno(2, 4)
  local recorrido = inicio .. "; " .. al_azar_sobre(c, 20)
  local nuevas = {}
  for clave in pairs(_G) do
    if not globales_previas[clave] and clave ~= "Cola" then nuevas[#nuevas + 1] = tostring(clave) end
  end
  if rawget(_G, "Cola") ~= nil then nuevas[#nuevas + 1] = "Cola" end
  table.sort(nuevas)
  return recorrido .. "; globales nuevas: " .. (#nuevas == 0 and "ninguna" or table.concat(nuevas, ", "))
end

-- Con table.remove(t, 1), vaciar doscientos mil elementos cuesta del orden de veinte mil millones
-- de movimientos; con índices de cabeza y cola, décimas de segundo. Lo observado es una suma de lo
-- que sale, en su orden, para que no se pueda escribir sin una cola que funcione, y el tiempo lo
-- mide Programator desde fuera (`segundos_maximos` en la ficha). La capacidad queda siempre por
-- debajo de `n` (de 1 a 1000 menos): con capacidad `n`, una cola sin tope observaría lo mismo.
function pruebas.meter_y_sacar_son_de_coste_constante()
  local n = 200000
  local c = Cola.nueva(n - al_azar(1, 1000))
  local metidos, suma = 0, 0
  for _ = 1, n do if c:meter(al_azar(1, 1000000)) then metidos = metidos + 1 end end
  for i = 1, n do
    local valor = c:sacar()
    if valor ~= nil then suma = (suma + valor * (i % 9973)) % 2147483647 end
  end
  return string.format("metidos: %d, suma de lo sacado: %d", metidos, suma)
end

local nombre = arg[1] or ""
local prueba = pruebas[nombre]
if not prueba then
  io.stderr:write("no existe la prueba «" .. nombre .. "»\n")
  os.exit(2)
end
local ok, observado = pcall(prueba)
if not ok then observado = "lanzó un error" end
print("OBSERVADO " .. nombre .. ": " .. tostring(observado))
os.exit(0)
