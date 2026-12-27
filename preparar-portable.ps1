# Prepara la carpeta portable de Programator en Windows: descarga el motor de inferencia y el
# modelo, los coloca donde el programa los espera y comprueba que todo cuadra.
#
# Lo que hace, en una frase: lo que tendrias que hacer tu a mano, pero sin equivocarte de version
# ni dejarte un fichero a medias.
#
# Lo que NO hace: no toca nada fuera de esta carpeta, no instala nada en el sistema y no escribe
# en el registro de Windows. Si borras la carpeta, no queda rastro.
#
# Si algo falla, el script te dice que fichero necesitaba, de donde lo intentaba sacar, cuanto
# tiene que pesar y donde dejarlo. Con eso puedes terminar la instalacion a mano. El documento
# «docs/instalacion-paso-a-paso.md» lo explica entero.

param(
    # Salta la descarga del modelo. Util si ya tienes un GGUF y prefieres apuntar a el desde
    # «programator.toml» en vez de bajar otros trece gigas.
    [switch]$SinModelo,
    # Pone otra vez el motor de fabrica, y el modelo aunque ya este. Lo que haya en «descargas/» o a
    # medias se comprueba y se aprovecha si esta bien.
    [switch]$Rehacer
)

$ErrorActionPreference = "Stop"

# ---------------------------------------------------------------------------------------------
# LO QUE SE VA A DESCARGAR
#
# Todo lo que puede cambiar de una version a otra esta aqui arriba, con nombre y comentario, y no
# escondido en mitad del script. Si manana quieres otra compilacion del motor o otro modelo, se
# cambia aqui y en ningun otro sitio.
# ---------------------------------------------------------------------------------------------

# La compilacion de llama.cpp que se instala no se escribe aqui: es la que nombra «fabrica» en
# «motor/compatibles.toml», la lista de compilaciones comprobadas con Programator, junto con sus
# paquetes, sus sumas y sus tamanos. Programator lee el mismo fichero, asi que los dos no pueden
# discrepar.
$ListaDeCompilaciones = Join-Path $PSScriptRoot "motor\compatibles.toml"

# La variante que instala este guion: la que publica llama.cpp para Windows, contra CUDA 12.4. Es
# el nombre con que aparece en la lista. Son dos paquetes: el motor y la biblioteca de calculo de
# NVIDIA que necesita para usar la tarjeta, que llama.cpp publica aparte.
$VarianteDelMotor = "windows-cuda-12.4-x64"

# Donde se publican los paquetes de cada compilacion de llama.cpp.
$PublicacionesDeLlama = "https://github.com/ggml-org/llama.cpp/releases/download"

# Lo que se anota junto al motor instalado: que compilacion y que variante son. Programator lo lee
# para saber si el motor es suyo y si hay otro mas nuevo.
$NombreDeLaFichaDelMotor = "motor.toml"

# Dentro de «herramientas/», donde se desempaqueta el motor antes de ponerlo. Se borra al acabar: si
# esta, el guion se corto. Programator conoce este nombre y no toca el motor mientras falte.
$CarpetaDeLaPreparacion = "motor-preparacion"

# Dentro de «herramientas/», donde se apartan las bibliotecas de llama.cpp que habia y que el motor
# nuevo no trae.
$CarpetaDeLoApartado = "motor-apartado"

# La marca de Programator de que un cambio del motor se quedo a medias. Lo termina el al arrancar.
$MarcaDeUnCambio = "motor-cambio.toml"

# El modelo con el que se ha medido todo lo que dice la carpeta «evaluacion». Programator no esta
# atado a el: cualquier GGUF vale, y se elige en «[motor] modelo» del TOML.
$Modelo = @{
    Nombre  = "Devstral-Small-2-24B-Instruct-2512-Q4_K_M.gguf"
    Url     = "https://huggingface.co/unsloth/Devstral-Small-2-24B-Instruct-2512-GGUF/resolve/main/Devstral-Small-2-24B-Instruct-2512-Q4_K_M.gguf"
    Sha256  = "d14ba9edee1bb4c4996a726deb81e49ae81800a3216f0774634238c380aee496"
    Bytes   = 14334446752
    # Se guarda con un nombre mas corto, que es el que trae escrito el TOML de ejemplo.
    Destino = "devstral-small-2-24b-Q4_K_M.gguf"
}

# Margen de disco que se exige por encima de lo que ocupan las descargas, para no dejar la maquina
# sin sitio justo al terminar.
$MargenDeDiscoGiB = 3
# Cuantas veces lo que pesan los paquetes del motor se cuenta que ocupa el motor descomprimido. Los
# mirados el 27/12/2026 ocupan 1,9 veces lo que pesan; se redondea hacia arriba.
$VecesElPesoDelMotor = 2

# Segundos que se espera a que conteste «nvidia-smi», que con el controlador estropeado puede no volver
# nunca. Los mismos que espera Programator.
$TopeDeNvidiaSmiS = 10

# ---------------------------------------------------------------------------------------------
# LOS MODULOS DE POWERSHELL
# ---------------------------------------------------------------------------------------------

# Pone delante los modulos de este PowerShell si antes estan los de otro.
#
# Windows PowerShell 5.1 y PowerShell 7 tienen modulos distintos con los mismos nombres y los buscan en
# la misma variable, PSModulePath. Si desde PowerShell 7 se lanza un programa (una consola «cmd», un
# editor) y desde el se lanza este script con el 5.1, la variable llega con los del 7 delante: el 5.1
# los carga, se queda sin «Get-FileHash» y «Expand-Archive» falla. Solo cambia la variable de este
# proceso, y solo si hace falta. Se escribe sin ordenes de PowerShell para no cargar antes ningun modulo.
function Poner-Delante-Los-Modulos-Propios {
    $propios = "$PSHOME\Modules"
    $primeros = $null
    foreach ($carpeta in $env:PSModulePath -split ";") {
        if ($carpeta -and [System.IO.Directory]::Exists("$carpeta\Microsoft.PowerShell.Utility")) {
            $primeros = $carpeta
            break
        }
    }
    if ($primeros -ne $propios) { $env:PSModulePath = "$propios;$env:PSModulePath" }
}
Poner-Delante-Los-Modulos-Propios

# ---------------------------------------------------------------------------------------------
# UTILIDADES
# ---------------------------------------------------------------------------------------------

function Escribir-Titulo($texto) {
    Write-Host ""
    Write-Host "=== $texto ===" -ForegroundColor Cyan
}

# Lee de la lista de compilaciones la de fabrica y sus paquetes de esta variante.
#
# La lista es TOML, pero escrita a proposito para poder leerla linea a linea sin un lector de TOML,
# que Windows PowerShell 5.1 no trae: cada clave que importa va en su linea, como
# «clave = "valor"» o «clave = numero». Devuelve $null si falta algo, para que el guion se pare
# en vez de descargar a ciegas.
function Leer-Compilacion-De-Fabrica($ruta, $variante) {
    if (-not (Test-Path $ruta)) { return $null }
    $fabrica = $null
    $version = $null
    $seccion = "raiz"
    $paquetes = @()
    $paquete = $null
    foreach ($linea in Get-Content -Encoding UTF8 -Path $ruta) {
        $limpia = $linea.Trim()
        if ($limpia -eq "[[compilacion]]") {
            if ($paquete) { $paquetes += $paquete; $paquete = $null }
            $seccion = "compilacion"
            $version = $null
            continue
        }
        if ($limpia -eq "[[compilacion.paquete]]") {
            if ($paquete) { $paquetes += $paquete }
            $paquete = @{ Version = $version }
            $seccion = "paquete"
            continue
        }
        if ($limpia -notmatch '^([a-z0-9_]+)\s*=\s*(?:"([^"]*)"|([0-9]+))\s*$') { continue }
        $clave = $Matches[1]
        $valor = if ($Matches[2] -ne $null) { $Matches[2] } else { $Matches[3] }
        switch ($seccion) {
            "raiz" { if ($clave -eq "fabrica") { $fabrica = $valor } }
            "compilacion" { if ($clave -eq "version") { $version = $valor } }
            "paquete" { $paquete[$clave] = $valor }
        }
    }
    if ($paquete) { $paquetes += $paquete }
    if (-not $fabrica) { return $null }

    $elegidos = @()
    foreach ($p in $paquetes) {
        if ($p.Version -ne $fabrica -or $p.variante -ne $variante) { continue }
        if ($p.sha256 -notmatch '^[0-9a-fA-F]{64}$') { return $null }
        if (-not ($p.bytes -match '^[0-9]+$') -or [int64]$p.bytes -le 0) { return $null }
        if (-not $p.nombre -or $p.nombre -match '[\\/]' -or $p.nombre -match '\.\.') { return $null }
        $elegidos += @{
            Nombre = $p.nombre
            Url    = "$PublicacionesDeLlama/$fabrica/$($p.nombre)"
            Sha256 = $p.sha256.ToLower()
            Bytes  = [int64]$p.bytes
        }
    }
    if ($elegidos.Count -eq 0) { return $null }
    return @{ Version = $fabrica; Paquetes = $elegidos }
}

function Escribir-Bien($texto) { Write-Host "  $texto" -ForegroundColor Green }
function Escribir-Nota($texto) { Write-Host "  $texto" -ForegroundColor Gray }
function Escribir-Aviso($texto) { Write-Host "  $texto" -ForegroundColor Yellow }

# Dice que hacer a mano con un fichero que el script no ha podido traer.
#
# Se llama tanto al fallar una descarga como al no cuadrar una suma. En los dos casos la salida es
# la misma: aqui tienes la direccion, el peso y el sitio; hazlo tu y vuelve a lanzar el script,
# que se saltara lo que ya este bien.
function Explicar-Descarga-Manual($pieza, $carpetaDestino, $causa) {
    Write-Host ""
    Write-Host "  NO SE PUDO CONSEGUIR: $($pieza.Nombre)" -ForegroundColor Red
    Write-Host "  Causa: $causa" -ForegroundColor Red
    Write-Host ""
    Write-Host "  Que hacer a mano:" -ForegroundColor Yellow
    Write-Host "    1. Abre esta direccion en el navegador:"
    Write-Host "       $($pieza.Url)"
    Write-Host "    2. Comprueba que el fichero pesa exactamente $($pieza.Bytes) bytes."
    Write-Host "    3. Dejalo en:  $carpetaDestino"
    Write-Host "    4. Vuelve a lanzar este script con las mismas opciones: se saltara lo que ya este bien."
    Write-Host ""
    Write-Host "    Su suma SHA-256, por si quieres comprobarla:"
    Write-Host "       $($pieza.Sha256)"
    Write-Host "    En PowerShell:  Get-FileHash -Algorithm SHA256 <fichero>"
    Write-Host ""
    Write-Host "  Si la direccion ya no existe, el documento de instalacion explica de donde sacar" -ForegroundColor Yellow
    Write-Host "  un sustituto y que hace falta que cumpla. Es «INSTALACION.md» si vienes del paquete," -ForegroundColor Yellow
    Write-Host "  o «docs/instalacion-paso-a-paso.md» si has clonado el repositorio." -ForegroundColor Yellow
}

# Traduce el codigo con el que termino «curl.exe» a una frase que se entienda.
#
# Un «codigo 22» no le dice nada a nadie. Saber que el servidor contesto que ese fichero ya no
# existe, en cambio, te manda derecho a la parte del documento que explica de donde sacar un
# sustituto. Los codigos son los que documenta el propio curl.
function Explicar-Codigo-De-Curl($codigo) {
    switch ($codigo) {
        6  { return "no se pudo resolver el nombre del servidor: parece que no hay conexion, o un DNS que no responde" }
        7  { return "no se pudo conectar con el servidor: puede ser un cortafuegos, un proxy o que el servidor este caido" }
        22 { return "el servidor contesto con un error. Lo mas probable es que ese fichero ya no este en esa direccion" }
        23 { return "fallo al escribir en el disco: comprueba el espacio libre y los permisos de esta carpeta" }
        28 { return "se agoto el tiempo de espera: la conexion es demasiado lenta o se ha quedado parada" }
        35 { return "fallo al establecer la conexion segura: revisa la fecha y hora del sistema, y si hay un proxy de por medio" }
        56 { return "la conexion se corto mientras se recibian los datos" }
        60 { return "no se pudo verificar el certificado del servidor: suele pasar detras de un proxy corporativo" }
        default { return "«curl.exe» termino con el codigo $codigo" }
    }
}

# Los bytes que tiene un fichero; cero si no esta.
function Peso-De($ruta) {
    if (Test-Path -LiteralPath $ruta) { return (Get-Item -LiteralPath $ruta).Length }
    return 0
}

# Los bytes que suman los ficheros de una carpeta; cero si no esta.
function Peso-De-La-Carpeta($ruta) {
    $ficheros = Get-ChildItem -LiteralPath $ruta -Recurse -Force -File -ErrorAction SilentlyContinue
    return [int64]($ficheros | Measure-Object -Property Length -Sum).Sum
}

# Los bytes que faltan por bajar de una pieza en su carpeta. Una que pesa de mas se borra antes de
# bajarla, asi que no hace falta mas sitio que el que ya ocupa.
function Lo-Que-Falta-De($pieza, $carpeta) {
    return [math]::Max([int64]0, $pieza.Bytes - (Peso-De (Join-Path $carpeta $pieza.Nombre)))
}

# Comprueba que un fichero es el que decimos que es: primero el peso, que es instantaneo, y solo
# despues la suma, que en trece gigas tarda un rato. Uno que pesa de menos se deja, por si se puede
# reanudar; uno que pesa de mas o cuya suma no cuadra se borra, porque reanudar no lo arreglaria. Si la
# suma no se puede calcular no se sabe como esta: el guion para y no lo borra.
function Es-El-Fichero-Correcto($ruta, $pieza) {
    if (-not (Test-Path -LiteralPath $ruta)) { return $false }
    $tamano = Peso-De $ruta
    if ($tamano -lt $pieza.Bytes) {
        Escribir-Nota "«$($pieza.Nombre)» esta a medias: $tamano de $($pieza.Bytes) bytes."
        return $false
    }
    if ($tamano -gt $pieza.Bytes) {
        Escribir-Nota "«$($pieza.Nombre)» pesa $tamano bytes y deberia pesar $($pieza.Bytes). Se borra."
        Remove-Item -LiteralPath $ruta -Force
        return $false
    }
    Escribir-Nota "Comprobando la suma de «$($pieza.Nombre)»... (en ficheros grandes tarda un poco)"
    $suma = (Get-FileHash -Algorithm SHA256 -LiteralPath $ruta -ErrorAction SilentlyContinue).Hash
    if (-not $suma) {
        Write-Host "ALTO: no se ha podido calcular la suma de «$($pieza.Nombre)». El fichero no se borra." -ForegroundColor Red
        Write-Host "      Mira si lo tiene abierto otro programa, si el disco falla o si no tienes permiso" -ForegroundColor Red
        Write-Host "      para leerlo, y vuelve a lanzar el script con las mismas opciones." -ForegroundColor Red
        exit 1
    }
    if ($suma.ToLower() -ne $pieza.Sha256.ToLower()) {
        Escribir-Nota "La suma no cuadra. Se borra."
        Remove-Item -LiteralPath $ruta -Force
        return $false
    }
    return $true
}

# Descarga con «curl.exe», que viene con Windows desde la version 1803 y sabe reanudar.
#
# No se usa «Invoke-WebRequest» a proposito: en Windows PowerShell 5.1 se guarda la respuesta
# entera en memoria antes de escribirla, y con un fichero de trece gigas eso no acaba bien.
function Descargar($pieza, $destino) {
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    if (-not $curl) {
        return "no se encontro «curl.exe», que viene con Windows 10 a partir de la version 1803"
    }
    Write-Host "  Descargando $($pieza.Nombre)..."
    Write-Host "  (son $([math]::Round($pieza.Bytes / 1GB, 2)) GiB; si se corta, vuelve a lanzar el script con las mismas opciones y sigue)"
    # «curl.exe» escribe su barra de progreso por la salida de errores, y con
    # «$ErrorActionPreference = Stop» PowerShell trata eso como un error fatal: la descarga se
    # abortaba nada mas empezar, sin haber fallado nada. Se baja la guardia solo alrededor de esta
    # llamada y se decide por el codigo de salida, que es lo que de verdad dice si fue bien.
    $guardiaPrevia = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    # «-C -» reanuda donde se quedo, «-L» sigue las redirecciones y «--fail» convierte un 404 en
    # un error de verdad en vez de guardar la pagina de error como si fuera el fichero.
    & curl.exe -L --fail -C - --progress-bar -o $destino $pieza.Url
    $codigo = $LASTEXITCODE
    $ErrorActionPreference = $guardiaPrevia

    # El 33 es «el servidor no admite reanudar». Pasa cuando el fichero local ya esta entero o
    # cuando la direccion redirige a un sitio que no lo permite: se reintenta desde cero.
    if ($codigo -eq 33) {
        Escribir-Nota "El servidor no deja reanudar. Se descarga desde cero."
        Remove-Item -Force $destino -ErrorAction SilentlyContinue
        $ErrorActionPreference = "Continue"
        & curl.exe -L --fail --progress-bar -o $destino $pieza.Url
        $codigo = $LASTEXITCODE
        $ErrorActionPreference = $guardiaPrevia
    }

    if ($codigo -ne 0) {
        return (Explicar-Codigo-De-Curl $codigo)
    }
    return $null
}

# Trae una pieza si hace falta: la salta si ya esta bien, la descarga si no, y verifica siempre.
# Devuelve $true si al terminar el fichero esta y es el correcto.
#
# Si se reanuda una que estaba a medias y el resultado no cuadra, lo que habia estaba mal, y se descarga
# una vez mas, desde cero. Una descarga que termina y no cuadra no se queda: reanudarla no la arreglaria.
function Asegurar-Pieza($pieza, $carpeta) {
    $destino = Join-Path $carpeta $pieza.Nombre

    if (Es-El-Fichero-Correcto $destino $pieza) {
        Escribir-Bien "«$($pieza.Nombre)» ya estaba y es correcto. Se salta."
        return $true
    }
    $veces = if ((Peso-De $destino) -eq 0) { 1 } else { 2 }

    for ($vez = 1; $vez -le $veces; $vez++) {
        $fallo = Descargar $pieza $destino
        if ($fallo) {
            Explicar-Descarga-Manual $pieza $carpeta $fallo
            return $false
        }
        if (Es-El-Fichero-Correcto $destino $pieza) {
            Escribir-Bien "«$($pieza.Nombre)» descargado y verificado."
            return $true
        }
        Remove-Item -LiteralPath $destino -Force -ErrorAction SilentlyContinue
    }
    Explicar-Descarga-Manual $pieza $carpeta "el fichero descargado no coincide con lo esperado"
    return $false
}

# Dice que hay que hacer con el motor, sin tocar nada:
#   poner           no hay, o se rehace;
#   dejar           el que hay vale;
#   de-programator  falta porque Programator lo estaba cambiando, y lo termina el.
function Decidir-Sobre-El-Motor {
    if ($Rehacer) { return "poner" }
    if (Test-Path -LiteralPath (Join-Path $Herramientas "llama-server.exe")) { return "dejar" }
    $hayMarca = Test-Path -LiteralPath (Join-Path $Herramientas $MarcaDeUnCambio)
    $hayPreparacion = Test-Path -LiteralPath (Join-Path $Herramientas $CarpetaDeLaPreparacion)
    if ($hayMarca -and -not $hayPreparacion) { return "de-programator" }
    return "poner"
}

# Cuenta lo decidido sobre el motor. Si el que hay vale, quita lo que quedara de una preparacion cortada
# antes de cambiarlo.
function Atender-El-Motor-Que-Hay {
    switch ($sobreElMotor) {
        "dejar" {
            $preparacion = Join-Path $Herramientas $CarpetaDeLaPreparacion
            Remove-Item -LiteralPath $preparacion -Recurse -Force -ErrorAction SilentlyContinue
            Escribir-Bien "«herramientas/llama-server.exe» ya esta. Se salta el motor entero."
        }
        "de-programator" {
            Escribir-Aviso "Programator estaba cambiando el motor y se corto a medias. El motor no se toca:"
            Escribir-Aviso "lo termina Programator la proxima vez que arranque. Si no puede, lanza este"
            Escribir-Aviso "script con «-Rehacer -SinModelo»: pone el motor de fabrica y no vuelve a bajar"
            Escribir-Aviso "el modelo."
        }
    }
}

# Aparta las bibliotecas de llama.cpp sueltas en «herramientas/» que no estan entre los nombres que se
# le dan, los del motor nuevo: son de otra compilacion y el motor carga las que encuentra a su lado.
# Se conocen por el nombre. No se borran, porque pudo ponerlas la persona.
function Apartar-Las-De-Otra-Compilacion($nombresNuevos) {
    $sobran = @(Get-ChildItem -LiteralPath $Herramientas -Force -File | Where-Object {
        $_.Name -match '^(ggml|llama|mtmd).*\.dll$' -and $nombresNuevos -notcontains $_.Name
    })
    if ($sobran.Count -eq 0) { return }
    $nombre = $CarpetaDeLoApartado
    for ($numero = 2; Test-Path -LiteralPath (Join-Path $Herramientas $nombre); $numero++) {
        $nombre = "$CarpetaDeLoApartado-$numero"
    }
    $apartado = Join-Path $Herramientas $nombre
    New-Item -ItemType Directory -Path $apartado | Out-Null
    foreach ($fichero in $sobran) {
        Move-Item -LiteralPath $fichero.FullName -Destination (Join-Path $apartado $fichero.Name) -Force
    }
    Escribir-Aviso "En «herramientas/» habia bibliotecas de otra compilacion del motor. Se han"
    Escribir-Aviso "apartado en «herramientas/$nombre/». Si no las quieres, borra esa carpeta."
}

# Pone en «herramientas/» el motor de los paquetes ya descargados. Se desempaqueta aparte y se sube
# entero. Lo primero que se quita es el «llama-server.exe» que hubiera, y es lo ultimo que llega: si
# se corta por el medio no hay «llama-server.exe», y la vez siguiente se pone entero. Si algo falla,
# lanza el error.
function Poner-El-Motor {
    $preparacion = Join-Path $Herramientas $CarpetaDeLaPreparacion
    $servidor = Join-Path $Herramientas "llama-server.exe"
    $rutaDeLaFicha = Join-Path $Herramientas $NombreDeLaFichaDelMotor
    if (Test-Path -LiteralPath $preparacion) { Remove-Item -LiteralPath $preparacion -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $preparacion | Out-Null

    Write-Host "  Descomprimiendo..."
    foreach ($pieza in $Compilacion.Paquetes) {
        Expand-Archive -LiteralPath (Join-Path $Descargas $pieza.Nombre) -DestinationPath $preparacion -Force
    }
    $desempaquetado = @(Get-ChildItem -LiteralPath $preparacion -Recurse -Force -File)
    $nuevo = $desempaquetado | Where-Object { $_.Name -eq "llama-server.exe" } | Select-Object -First 1
    if (-not $nuevo) {
        Remove-Item -LiteralPath $preparacion -Recurse -Force
        throw "en los paquetes de «descargas/» no aparece «llama-server.exe»"
    }

    foreach ($vieja in $servidor, $rutaDeLaFicha) {
        if (Test-Path -LiteralPath $vieja) { Remove-Item -LiteralPath $vieja -Force }
    }
    Apartar-Las-De-Otra-Compilacion @($desempaquetado | ForEach-Object { $_.Name })
    # Todo va suelto junto a «llama-server.exe»: es donde busca sus bibliotecas.
    foreach ($fichero in $desempaquetado) {
        if ($fichero.Name -eq "llama-server.exe") { continue }
        Move-Item -LiteralPath $fichero.FullName -Destination (Join-Path $Herramientas $fichero.Name) -Force
    }
    # Sin BOM y con saltos de linea de Unix, como el resto de ficheros TOML de Programator.
    $ficha = "# Lo escribe el guion de preparacion al instalar el motor en esta carpeta.`n" +
        "compilacion = `"$VersionDelMotor`"`nvariante = `"$VarianteDelMotor`"`n"
    [System.IO.File]::WriteAllText($rutaDeLaFicha, $ficha)
    Move-Item -LiteralPath $nuevo.FullName -Destination $servidor -Force
    # El motor ya esta puesto: lo que no se pueda borrar aqui no lo estropea.
    Remove-Item -LiteralPath $preparacion -Recurse -Force -ErrorAction SilentlyContinue
}

# Si se va a bajar el modelo: no se pide saltarlo y no esta, o se rehace todo.
function Hay-Que-Bajar-El-Modelo {
    return (-not $SinModelo) -and ($Rehacer -or -not (Test-Path -LiteralPath $rutaModelo))
}

# Los bytes de disco que hacen falta: lo que queda por bajar, lo que ocupa el motor descomprimido si se
# va a poner, y el margen. Cero si no hay que bajar ni poner nada. Lo que dejo una preparacion cortada se
# descuenta, porque se borra al poner el motor.
function Bytes-Que-Hacen-Falta {
    [int64]$total = 0
    if ($sobreElMotor -eq "poner") {
        foreach ($pieza in $Compilacion.Paquetes) {
            $total += $pieza.Bytes * $VecesElPesoDelMotor + (Lo-Que-Falta-De $pieza $Descargas)
        }
    }
    if (Hay-Que-Bajar-El-Modelo) { $total += Lo-Que-Falta-De $Modelo $Modelos }
    if ($total -ne 0) { $total += $MargenDeDiscoGiB * 1GB }
    if ($sobreElMotor -eq "poner") {
        $total -= Peso-De-La-Carpeta (Join-Path $Herramientas $CarpetaDeLaPreparacion)
        $total = [math]::Max([int64]0, $total)
    }
    return $total
}

# Las tarjetas que nombra «nvidia-smi», una por linea con su memoria. Ninguna si el no responde bien y a
# tiempo: sin tarjeta puede terminar bien y decir «No devices were found». La memoria que no sabe la da
# entre corchetes.
#
# Se lanza como proceso aparte, y no con «&», para no esperarle mas de la cuenta: si se pasa, se le mata y
# no se mira si ha muerto, porque atascado dentro del controlador no muere. Sus dos salidas se leen
# mientras corre, para que no se pare con una llena.
function Leer-Tarjetas-De-Nvidia($programa) {
    $tope = $TopeDeNvidiaSmiS * 1000
    $orden = New-Object System.Diagnostics.ProcessStartInfo
    $orden.FileName = $programa
    $orden.Arguments = "--query-gpu=name,memory.total --format=csv,noheader"
    $orden.UseShellExecute = $false
    $orden.CreateNoWindow = $true
    $orden.RedirectStandardOutput = $true
    $orden.RedirectStandardError = $true
    try {
        $proceso = [System.Diagnostics.Process]::Start($orden)
        $dicho = $proceso.StandardOutput.ReadToEndAsync()
        $null = $proceso.StandardError.ReadToEndAsync()
        if (-not $proceso.WaitForExit($tope)) {
            $proceso.Kill()
            return
        }
        if ($proceso.ExitCode -ne 0 -or -not $dicho.Wait($tope)) { return }
        $dicho.Result -split "`r?`n" | Where-Object { $_ -match ', (\d+ MiB|\[.*\])$' }
    } catch { }
}

# ---------------------------------------------------------------------------------------------
# COMPROBACIONES ANTES DE EMPEZAR
# ---------------------------------------------------------------------------------------------

Escribir-Titulo "Preparando la carpeta portable de Programator"

$Aqui = $PSScriptRoot
# PowerShell toma los corchetes de una ruta por comodines, y «Expand-Archive» no deja evitarlo.
if ($Aqui -match '[\[\]]') {
    Write-Host "ALTO: la ruta de esta carpeta tiene corchetes, y con ellos PowerShell no puede poner" -ForegroundColor Red
    Write-Host "      el motor. Cambia el nombre de la carpeta que los lleva y vuelve a lanzar el script." -ForegroundColor Red
    exit 1
}
Set-Location $Aqui
$Herramientas = Join-Path $Aqui "herramientas"
$Descargas = Join-Path $Aqui "descargas"
$Modelos = Join-Path $Aqui "modelos"
$rutaModelo = Join-Path $Modelos $Modelo.Destino

if (-not (Test-Path (Join-Path $Aqui "programator.ejemplo.toml"))) {
    Write-Host "ALTO: este script tiene que ejecutarse dentro de la carpeta de Programator," -ForegroundColor Red
    Write-Host "      la que trae «programator.ejemplo.toml». Aqui no esta." -ForegroundColor Red
    exit 1
}

$Compilacion = Leer-Compilacion-De-Fabrica $ListaDeCompilaciones $VarianteDelMotor
if (-not $Compilacion) {
    Write-Host "ALTO: no se ha podido leer la compilacion del motor de «motor/compatibles.toml»." -ForegroundColor Red
    Write-Host "      Tiene que estar junto a este script, nombrar la de fabrica y traer sus paquetes" -ForegroundColor Red
    Write-Host "      para «$VarianteDelMotor». Vuelve a descargar el paquete de Programator." -ForegroundColor Red
    exit 1
}
$VersionDelMotor = $Compilacion.Version
$sobreElMotor = Decidir-Sobre-El-Motor

$hacenFalta = Bytes-Que-Hacen-Falta
$unidad = (Get-Item $Aqui).PSDrive.Name
$libreGiB = [math]::Round((Get-PSDrive $unidad).Free / 1GB, 1)
if ($hacenFalta -eq 0) {
    Write-Host "  Espacio libre en $($unidad):  $libreGiB GiB     No hay nada que descargar."
} else {
    $necesarioGiB = [math]::Round($hacenFalta / 1GB, 1)
    Write-Host "  Espacio libre en $($unidad):  $libreGiB GiB     Hace falta: unos $necesarioGiB GiB"
    if ($libreGiB -lt $necesarioGiB) {
        $salida = "Libera espacio."
        if (Hay-Que-Bajar-El-Modelo) { $salida = "Libera espacio o usa «-SinModelo» si ya tienes uno." }
        Write-Host "ALTO: no hay sitio suficiente. $salida" -ForegroundColor Red
        exit 1
    }
}

$smi = Get-Command nvidia-smi -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
$tarjetas = if ($smi) { @(Leer-Tarjetas-De-Nvidia $smi.Path) } else { @() }
if ($tarjetas) {
    Escribir-Bien "Tarjeta NVIDIA detectada. El motor podra usar la GPU."
    foreach ($tarjeta in $tarjetas) { Write-Host "  $tarjeta" }
} elseif ($smi) {
    Escribir-Aviso "«nvidia-smi» esta, pero falla, no contesta o no nombra ninguna tarjeta: o no hay"
    Escribir-Aviso "tarjeta NVIDIA o su controlador no funciona. Lanzalo tu para ver que dice. La"
    Escribir-Aviso "instalacion sigue, pero mientras siga asi el modelo correra por CPU y sera muy lento."
} else {
    Escribir-Aviso "No se ha encontrado «nvidia-smi», asi que probablemente no hay tarjeta NVIDIA"
    Escribir-Aviso "con sus controladores instalados. La instalacion sigue, pero el modelo correra"
    Escribir-Aviso "por CPU y sera muy lento. Con una tarjeta de otra marca, hara falta una"
    Escribir-Aviso "compilacion distinta de llama.cpp: mira «docs/instalacion-paso-a-paso.md»."
}

# ---------------------------------------------------------------------------------------------
# EL MOTOR
# ---------------------------------------------------------------------------------------------

Escribir-Titulo "1 de 3. El motor de inferencia ($VersionDelMotor)"

New-Item -ItemType Directory -Force -Path $Herramientas | Out-Null
New-Item -ItemType Directory -Force -Path $Descargas | Out-Null

Atender-El-Motor-Que-Hay
if ($sobreElMotor -eq "poner") {
    foreach ($pieza in $Compilacion.Paquetes) {
        if (-not (Asegurar-Pieza $pieza $Descargas)) { exit 1 }
    }
    try {
        Poner-El-Motor
    } catch {
        Write-Host "ALTO: el motor no ha quedado puesto." -ForegroundColor Red
        Write-Host "      Causa: $($_.Exception.Message)" -ForegroundColor Red
        Write-Host "      Si Programator esta abierto, cierralo. Despues vuelve a lanzar el script con" -ForegroundColor Red
        Write-Host "      las mismas opciones." -ForegroundColor Red
        if ((Hay-Que-Bajar-El-Modelo) -and (Test-Path -LiteralPath $rutaModelo)) {
            Write-Host "      Anade «-SinModelo» para no volver a bajar el modelo, que ya lo tienes." -ForegroundColor Red
        }
        exit 1
    }
    Escribir-Bien "Motor colocado en «herramientas/»."
}

# ---------------------------------------------------------------------------------------------
# EL MODELO
# ---------------------------------------------------------------------------------------------

Escribir-Titulo "2 de 3. El modelo"

New-Item -ItemType Directory -Force -Path $Modelos | Out-Null

if ($SinModelo) {
    Escribir-Aviso "Saltado por «-SinModelo». Acuerdate de apuntar «[motor] modelo» de tu"
    Escribir-Aviso "«programator.toml» al fichero GGUF que quieras usar."
} elseif (-not (Hay-Que-Bajar-El-Modelo)) {
    Escribir-Bien "«modelos/$($Modelo.Destino)» ya esta. Se salta."
} else {
    if (-not (Asegurar-Pieza $Modelo $Modelos)) { exit 1 }
    Move-Item -Force -Path (Join-Path $Modelos $Modelo.Nombre) -Destination $rutaModelo
    Escribir-Bien "Modelo colocado como «modelos/$($Modelo.Destino)»."
}

# ---------------------------------------------------------------------------------------------
# LA CONFIGURACION, Y LA COMPROBACION FINAL
# ---------------------------------------------------------------------------------------------

Escribir-Titulo "3 de 3. La configuracion"

$toml = Join-Path $Aqui "programator.toml"
if (Test-Path $toml) {
    Escribir-Bien "«programator.toml» ya existe. No se toca: es tuyo."
} else {
    Copy-Item (Join-Path $Aqui "programator.ejemplo.toml") $toml
    Escribir-Bien "Creado «programator.toml» a partir del ejemplo."
    Escribir-Nota "Repasalo: viene comentado clave a clave. Tal como viene, Programator te pregunta la"
    Escribir-Nota "carpeta del proyecto al arrancar; para fijarla, descomenta la clave ruta de [carpeta]."
}

Escribir-Titulo "Comprobacion"

$exe = Join-Path $Aqui "programator.exe"
if (Test-Path $exe) {
    Write-Host ""
    & $exe --diagnostico
    Write-Host ""
    Escribir-Bien "Si el «Encaje» de arriba dice cuantas capas caben en tu tarjeta, esta listo."
    Escribir-Nota "Arranca con «programator.exe» y te pedira la carpeta del proyecto."
} else {
    Escribir-Aviso "No se ha encontrado «programator.exe» en esta carpeta."
    Escribir-Aviso "Si has clonado el repositorio en vez de descargar el paquete portable,"
    Escribir-Aviso "compilalo con «cargo build --release» y copia «target/release/programator.exe» aqui."
}

Write-Host ""
Escribir-Nota "La carpeta «descargas/» guarda los paquetes comprimidos del motor. Puedes borrarla:"
Escribir-Nota "solo sirve para no tener que volver a bajarlos si algun dia rehaces la instalacion."
Write-Host ""
