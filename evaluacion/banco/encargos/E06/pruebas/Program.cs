// Pruebas que el modelo no ve, sobre su LectorLotes.cs.
// Uso: dotnet salida/banco_e06.dll <nombre> <semilla>. Cada prueba escribe lo que observa de la
// entrega en una línea «OBSERVADO <nombre>: <lo observado>», y termina con 0; con 2 si el nombre no
// existe. Aquí no se decide si pasa: Programator lanza antes estas mismas pruebas, con la misma
// semilla, sobre la entrega de referencia, y compara lo que observan las dos. La semilla la elige él
// al azar en cada pasada, y de ella salen los ficheros y los tamaños: lo observado no se puede
// adivinar sin resolver el encargo. Cada caso de error va detrás de una lectura normal, para que una
// entrega que no lee nada no lo pase. Los ficheros que escribe se borran al acabar.
//
// Con «generadores <semillas>» no prueba la entrega: mira las promesas de los generadores de abajo
// con cada semilla de 0 a <semillas>-1, e imprime GENERADORES_BIEN o la primera promesa rota. Lo
// lanza la prueba los_generadores_respetan_sus_restricciones de Programator; el banco no, porque no
// es una comprobación de la ficha.
//
// Con «barrido <semillas>» lanza cada prueba con cada semilla de 0 a <semillas>-1 y escribe lo que
// observa en una línea «OBSERVADO <nombre> <semilla>: <lo observado>». Lo lanza la prueba
// e06_distingue_cada_equivocada_con_cualquier_semilla de Programator, sobre la referencia y sobre
// cada entrega equivocada, para ver que ninguna semilla da un caso que no distinga.

using System.Text;

var semilla = args.Length > 1 && int.TryParse(args[1], out var leida) ? leida : 0;
var azar = new Random(semilla);
var creados = new List<string>();

if (args.Length > 1 && args[0] == "generadores")
{
    return Generadores(semilla);
}

var pruebas = new Dictionary<string, Func<Task<string>>>
{
    ["lotea_siete_lineas_de_tres_en_tres"] = async () =>
    {
        var tamano = azar.Next(2, 9);
        return $"{await Lotes(FicheroExacto(tamano), tamano)}; {await Lotes(FicheroConUnoAMedias(tamano), tamano)}";
    },
    // Si el lector reutiliza la misma lista y la vacía para el lote siguiente, lo ya entregado cambia.
    ["los_lotes_entregados_no_se_vacian"] = async () =>
    {
        var tamano = azar.Next(2, 6);
        var leidos = new List<string>();
        foreach (var ruta in new[] { FicheroExacto(tamano), FicheroConUnoAMedias(tamano) })
        {
            var guardados = new List<IReadOnlyList<string>>();
            await using var lector = new LectorLotes(ruta);
            await foreach (var lote in lector.LeerLotesAsync(tamano)) guardados.Add(lote);
            leidos.Add(Describir(guardados));
        }
        return string.Join("; ", leidos);
    },
    ["tamano_cero_lanza_argument_out_of_range"] = async () =>
        $"{await UnaLecturaNormal()}; {await LoQueLanza(0)}",
    ["tamano_negativo_lanza_argument_out_of_range"] = async () =>
        $"{await UnaLecturaNormal()}; {await LoQueLanza(-azar.Next(1, 1000))}",
    ["respeta_la_cancelacion"] = async () =>
    {
        var antes = await UnaLecturaNormal();
        var tamano = azar.Next(1, 6);
        var cancelar_tras = azar.Next(1, 4);
        await using var lector = new LectorLotes(Fichero(100));
        using var cancelacion = new CancellationTokenSource();
        var leidos = new List<IReadOnlyList<string>>();
        try
        {
            await foreach (var lote in lector.LeerLotesAsync(tamano, cancelacion.Token))
            {
                leidos.Add(lote);
                if (leidos.Count == cancelar_tras) cancelacion.Cancel();
            }
        }
        catch (OperationCanceledException)
        {
            return $"{antes}; {Describir(leidos)}; OperationCanceledException";
        }
        return $"{antes}; {Describir(leidos)}; sin cancelar";
    },
    ["un_fichero_vacio_no_emite_lotes"] = async () =>
    {
        var antes = await UnaLecturaNormal();
        var lotes = 0;
        await using var lector = new LectorLotes(Fichero(0));
        await foreach (var lote in lector.LeerLotesAsync(azar.Next(1, 10))) lotes++;
        return $"{antes}; lotes del vacío: {lotes}";
    },
    ["un_lote_mayor_que_el_fichero_lo_devuelve_entero"] = async () =>
    {
        var antes = await UnaLecturaNormal();
        var lineas = azar.Next(1, 20);
        return $"{antes}; {await Lotes(Fichero(lineas), lineas + azar.Next(1, 100))}";
    },
};

if (args.Length > 1 && args[0] == "barrido")
{
    for (var s = 0; s < semilla; s++)
    {
        foreach (var (cual, cada) in pruebas)
        {
            azar = new Random(s);
            Console.WriteLine($"OBSERVADO {cual} {s}: {await LoQueObserva(cada)}");
            BorrarLosCreados();
        }
    }
    return 0;
}

var nombre = args.Length > 0 ? args[0] : "";
if (!pruebas.TryGetValue(nombre, out var prueba))
{
    Console.Error.WriteLine($"no existe la prueba «{nombre}»");
    return 2;
}
var observado = await LoQueObserva(prueba);
Console.WriteLine($"OBSERVADO {nombre}: {observado}");
BorrarLosCreados();
return 0;

// Lo que observa una prueba; si lanza algo inesperado, lo que lanzó.
static async Task<string> LoQueObserva(Func<Task<string>> prueba)
{
    try
    {
        return await prueba();
    }
    catch (Exception fallo)
    {
        return $"lanzó {fallo.GetType().Name}";
    }
}

// Borra los ficheros que escribieron las pruebas. Uno que la entrega dejara abierto (en Windows no
// se puede borrar) se queda: lo observado ya está escrito.
void BorrarLosCreados()
{
    foreach (var ruta in creados)
    {
        try
        {
            File.Delete(ruta);
        }
        catch (IOException)
        {
        }
        catch (UnauthorizedAccessException)
        {
        }
    }
    creados.Clear();
}

// Un fichero con las líneas de Lineas(lineas).
string Fichero(int lineas)
{
    var ruta = Path.Combine(Path.GetTempPath(), $"banco-e06-{Guid.NewGuid():N}.txt");
    creados.Add(ruta);
    var texto = new StringBuilder();
    foreach (var linea in Lineas(lineas)) texto.Append(linea).Append('\n');
    File.WriteAllText(ruta, texto.ToString());
    return ruta;
}

// `lineas` líneas con palabras al azar, algunas con un espacio delante o detrás, y siempre una al
// menos, para que un lector que recorta las líneas observe otra cosa con cualquier semilla. Si son
// 2 o más, una de ellas, nunca la última, está vacía: el enunciado pide lotes de N líneas, y una
// línea vacía es una línea, así que un lector que se la salta, o que para en ella, observa otra
// cosa.
string[] Lineas(int lineas)
{
    var resultado = new string[lineas];
    for (var i = 0; i < lineas; i++)
    {
        var letras = new char[azar.Next(1, 9)];
        for (var j = 0; j < letras.Length; j++) letras[j] = (char)('a' + azar.Next(0, 26));
        resultado[i] = azar.Next(0, 4) switch
        {
            0 => " " + new string(letras),
            1 => new string(letras) + " ",
            _ => new string(letras),
        };
    }
    if (lineas == 0) return resultado;
    var vacia = lineas >= 2 ? azar.Next(0, lineas - 1) : -1;
    if (vacia >= 0) resultado[vacia] = "";
    // La que lleva el espacio seguro es otra que la vacía.
    var conEspacio = lineas >= 2 ? azar.Next(0, lineas - 1) : 0;
    if (vacia >= 0 && conEspacio >= vacia) conEspacio++;
    if (!TieneEspacioAUnLado(resultado[conEspacio]))
    {
        resultado[conEspacio] = azar.Next(0, 2) == 0 ? " " + resultado[conEspacio] : resultado[conEspacio] + " ";
    }
    return resultado;
}

static bool TieneEspacioAUnLado(string linea) => linea.StartsWith(' ') || linea.EndsWith(' ');

// De dos a cuatro lotes llenos de `tamano`, sin nada más: un lector que añade un lote vacío al
// final observa otra cosa.
int LineasExactas(int tamano) => tamano * azar.Next(2, 5);

// De dos a cuatro lotes llenos de `tamano` y uno a medias, de 1 a tamano-1 líneas: un lector que se
// deja el último lote, que no lo corta bien o que lo devuelve todo en un solo lote observa otra
// cosa. Las pruebas leen siempre un fichero de cada clase, para que ninguna semilla dé un caso que
// no distinga.
int LineasConUnoAMedias(int tamano) => tamano * azar.Next(2, 5) + azar.Next(1, tamano);

string FicheroExacto(int tamano) => Fichero(LineasExactas(tamano));

string FicheroConUnoAMedias(int tamano) => Fichero(LineasConUnoAMedias(tamano));

// Las promesas de LineasExactas, LineasConUnoAMedias y Lineas, con cada semilla de 0 a
// `semillas`-1 y cada tamaño que usan las pruebas (de 2 a 8). Sin escribir ningún fichero.
int Generadores(int semillas)
{
    const int TamanoMinimo = 2;
    const int TamanoMaximo = 8;
    for (var s = 0; s < semillas; s++)
    {
        azar = new Random(s);
        var conEspacioDelante = false;
        var conEspacioDetras = false;
        for (var tamano = TamanoMinimo; tamano <= TamanoMaximo; tamano++)
        {
            var exactas = LineasExactas(tamano);
            if (exactas % tamano != 0 || exactas / tamano < 2 || exactas / tamano > 4)
            {
                return Rota(s, tamano, $"el fichero exacto tiene {exactas} líneas");
            }
            var aMedias = LineasConUnoAMedias(tamano);
            if (aMedias % tamano == 0 || aMedias / tamano < 2 || aMedias / tamano > 4)
            {
                return Rota(s, tamano, $"el fichero con uno a medias tiene {aMedias} líneas");
            }
            // También un fichero de una sola línea, que no lleva la vacía pero sí el espacio.
            foreach (var cuantas in new[] { 1, 2, exactas, aMedias })
            {
                var lineas = Lineas(cuantas);
                conEspacioDelante |= Array.Exists(lineas, l => l.StartsWith(' '));
                conEspacioDetras |= Array.Exists(lineas, l => l.EndsWith(' '));
                var vacia = Array.IndexOf(lineas, "");
                if (cuantas >= 2 && (vacia < 0 || vacia == lineas.Length - 1))
                {
                    return Rota(s, tamano, $"{cuantas} líneas sin una vacía antes de la última");
                }
                if (!Array.Exists(lineas, TieneEspacioAUnLado))
                {
                    return Rota(s, tamano, $"{cuantas} líneas sin ninguna con un espacio a un lado");
                }
            }
        }
        if (!conEspacioDelante || !conEspacioDetras)
        {
            return Rota(s, TamanoMaximo, "ninguna línea con espacios delante o ninguna detrás");
        }
    }
    Console.WriteLine("GENERADORES_BIEN");
    return 0;
}

static int Rota(int semilla, int tamano, string que)
{
    Console.WriteLine($"GENERADOR_ROTO semilla {semilla}, tamaño {tamano}: {que}");
    return 1;
}

// Una lectura normal, la que va delante de cada caso de error para que una entrega que no lee nada
// no lo pase: un fichero con un número exacto de lotes y otro con uno a medias.
async Task<string> UnaLecturaNormal()
{
    var tamano = azar.Next(2, 5);
    return $"{await Lotes(FicheroExacto(tamano), tamano)}; {await Lotes(FicheroConUnoAMedias(tamano), tamano)}";
}

// Los lotes de `ruta` con `tamano`, como texto.
static async Task<string> Lotes(string ruta, int tamano)
{
    var lotes = new List<IReadOnlyList<string>>();
    await using var lector = new LectorLotes(ruta);
    await foreach (var lote in lector.LeerLotesAsync(tamano)) lotes.Add(lote);
    return Describir(lotes);
}

// Cada línea va entre corchetes: Programator quita los espacios de los lados de lo observado, y sin
// ellos se perdería el de delante de la primera línea o el de detrás de la última.
static string Describir(List<IReadOnlyList<string>> lotes) =>
    string.Join(" | ", lotes.Select(lote => string.Join(",", lote.Select(linea => $"[{linea}]"))));

// Se acepta que lance al llamar o al empezar a enumerar: el enunciado no exige cuál. Una excepción
// derivada de ArgumentOutOfRangeException cuenta como ella, como en su «catch».
async Task<string> LoQueLanza(int tamano)
{
    await using var lector = new LectorLotes(Fichero(3));
    try
    {
        await foreach (var lote in lector.LeerLotesAsync(tamano)) { }
    }
    catch (ArgumentOutOfRangeException)
    {
        return "ArgumentOutOfRangeException";
    }
    catch (Exception otra)
    {
        return otra.GetType().Name;
    }
    return "nada";
}
