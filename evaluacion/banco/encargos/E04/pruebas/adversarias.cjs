// Pruebas que el modelo no ve, sobre su config.ts ya compilado a build/config.js.
// Uso: node adversarias.cjs <nombre> <semilla>. Cada prueba escribe lo que observa de la entrega en
// una línea «OBSERVADO <nombre>: <lo observado>», y termina con 0; con 2 si el nombre no existe.
// Aquí no se decide si pasa: Programator lanza antes estas mismas pruebas, con la misma semilla,
// sobre la entrega de referencia, y compara lo que observan las dos. La semilla la elige él al azar
// en cada pasada, y de ella salen las entradas: lo observado no se puede adivinar sin resolver el
// encargo. Cada rechazo va detrás de una configuración válida, para que una entrega que lo rechaza
// todo no lo pase, y cada aceptación, junto a una configuración mal, para que no lo pase una que lo
// acepta todo o devuelve la entrada tal cual.
const fs = require('fs');

// Un generador propio (mulberry32), con la semilla de la orden.
let estado = Number.parseInt(process.argv[3] || '0', 10) >>> 0;
const siguiente = () => {
  estado = (estado + 0x6d2b79f5) >>> 0;
  let t = estado;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return (t ^ (t >>> 14)) >>> 0;
};
const entre = (desde, hasta) => desde + (siguiente() % (hasta - desde + 1));
const palabra = () =>
  Array.from({ length: entre(3, 12) }, () => String.fromCharCode(97 + entre(0, 25))).join('');

const { parsearConfig } = require('./build/config.js');

// Una configuración válida al azar, con depurar o sin él.
const valida = () => {
  const config = { puerto: entre(1, 65535), host: palabra(), reintentos: entre(0, 20) };
  if (entre(0, 1) === 1) config.depurar = entre(0, 1) === 1;
  return config;
};

// Lo que devuelve para una entrada: los campos del valor, en orden fijo, o «rechazada». depurar
// solo cuenta si venía en la entrada.
const describir = (entrada) => {
  const r = parsearConfig(entrada);
  if (r.ok !== true) return `${String(r.ok)}: rechazada`;
  const campos = [r.valor.puerto, r.valor.host, r.valor.reintentos];
  if (entrada !== null && typeof entrada === 'object' && 'depurar' in entrada) {
    campos.push(r.valor.depurar);
  }
  return `true: ${JSON.stringify(campos)}`;
};
const describir_todas = (...entradas) => entradas.map(describir).join(', ');
// Una válida y, detrás, las que hay que rechazar: cada una es la válida con `cambios`.
const tras_una_valida = (...cambios) => {
  const base = valida();
  return describir_todas(base, ...cambios.map((cambio) => ({ ...base, ...cambio })));
};

// Una válida con un campo mal, elegido al azar: la que hay que rechazar junto a las aceptaciones.
const una_mal = () => {
  const cambios = [
    { puerto: 65536 + entre(0, 1000) },
    { host: '' },
    { reintentos: -entre(1, 100) },
    { depurar: palabra() },
  ];
  return { ...valida(), ...cambios[entre(0, cambios.length - 1)] };
};

const pruebas = {
  acepta_una_configuracion_valida: () => describir_todas(valida(), valida(), valida(), una_mal()),
  acepta_depurar_cuando_es_booleano: () =>
    describir_todas(
      { ...valida(), depurar: true },
      { ...valida(), depurar: false },
      { ...valida(), depurar: palabra() },
    ),
  acumula_todos_los_errores: () => {
    // Tres o cuatro campos mal a la vez: tienen que salir todos los errores, no solo el primero.
    const mal = [
      { puerto: entre(0, 1) === 0 ? -entre(0, 1000) : 65536 + entre(0, 1000) },
      { host: '' },
      { reintentos: entre(0, 1) === 0 ? -entre(1, 100) : entre(0, 100) + 0.5 },
      { depurar: palabra() },
    ];
    const cuantos = entre(3, 4);
    const quitado = entre(0, 3);
    const elegidos = cuantos === 4 ? mal : mal.filter((_, i) => i !== quitado);
    const base = valida();
    const r = parsearConfig(Object.assign({ ...base }, ...elegidos));
    const errores = Array.isArray(r.error)
      ? (r.error.length >= cuantos ? 'todos' : String(r.error.length))
      : 'sin lista';
    return `${describir(base)}; ${String(r.ok)}, ${cuantos} mal, errores: ${errores}`;
  },
  rechaza_puertos_fuera_de_rango: () =>
    tras_una_valida({ puerto: -entre(0, 1000) }, { puerto: 65536 + entre(0, 100000) }),
  // NaN es de tipo number en JavaScript, y no está entre 1 y 65535.
  rechaza_puerto_nan: () => tras_una_valida({ puerto: NaN }),
  rechaza_reintentos_negativos_o_no_enteros: () =>
    tras_una_valida(
      { reintentos: -entre(1, 1000) },
      { reintentos: entre(0, 100) + 0.5 },
      { reintentos: Infinity },
    ),
  rechaza_host_vacio: () => tras_una_valida({ host: '' }),
  rechaza_depurar_que_no_es_booleano: () =>
    tras_una_valida({ depurar: palabra() }, { depurar: entre(0, 1) }),
  rechaza_lo_que_no_es_un_objeto: () =>
    `${describir(valida())}, ${describir_todas(null, undefined, `puerto=${entre(1, 65535)}`, entre(0, 1000))}`,
  // typeof [] === 'object': un validador que solo mira typeof deja pasar un array.
  rechaza_un_array: () => {
    const base = valida();
    return describir_todas(base, Object.assign([], base));
  },
};

const nombre = process.argv[2];
const prueba = pruebas[nombre];
if (!prueba) {
  console.error(`no existe la prueba «${nombre}»`);
  process.exit(2);
}
let observado;
try {
  observado = prueba();
} catch (fallo) {
  observado = `lanzó ${fallo && fallo.name ? fallo.name : typeof fallo}`;
}
// Escrita de forma síncrona: process.exit no espera a lo que quede por escribir en una tubería.
fs.writeSync(1, `OBSERVADO ${nombre}: ${observado}\n`);
process.exit(0);
