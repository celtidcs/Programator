# Trae el vigilante del canal de Gestor Agentes de su release publicado y lo deja en
# terceros/vigilante/, de donde lo toma empaquetado/contenido.txt.
#
# El paquete de
# Programator lleva gestor-vigilante, con su licencia y su LEEME, sacados del paquete de Gestor
# Agentes de la version que fija empaquetado/version-del-vigilante.txt. Su codigo fuente esta en
# https://github.com/celtidcs/gestor-agentes (GPL-3.0-or-later).
#
# Corre en Windows PowerShell 5.1 y en PowerShell 7, en Windows y en Linux. Necesita gh con acceso
# de lectura al repositorio. Se escribe sin tildes porque PowerShell 5.1 lee como ANSI un guion sin
# BOM.
#
# Uso:
#   ./empaquetado/traer-vigilante.ps1 -Sistema windows
#   ./empaquetado/traer-vigilante.ps1 -Sistema linux
#
# Falla (codigo distinto de cero) si esa version no esta publicada, si su paquete no tiene huella
# fijada aqui o no es el de esa huella, o si no trae el vigilante, la licencia o el LEEME.

param(
    [Parameter(Mandatory = $true)][ValidateSet('windows', 'linux')][string]$Sistema
)

$ErrorActionPreference = 'Stop'
# Los modulos de este PowerShell, delante: un 5.1 lanzado por un programa que se lanzo desde
# PowerShell 7 hereda los del 7, y con ellos no tiene Get-FileHash y Expand-Archive falla.
$env:PSModulePath = "$PSHOME/Modules" + [System.IO.Path]::PathSeparator + $env:PSModulePath
$Raiz = Split-Path -Parent $PSScriptRoot
$Repositorio = 'celtidcs/gestor-agentes'
$Version = (Get-Content -Raw (Join-Path $PSScriptRoot 'version-del-vigilante.txt')).Trim()
$Carpeta = "gestor-agentes-$Version"
$Extension = if ($Sistema -eq 'windows') { 'zip' } else { 'tar.gz' }
$Paquete = "$Carpeta-$Sistema-x86_64.$Extension"
$Vigilante = if ($Sistema -eq 'windows') { 'gestor-vigilante.exe' } else { 'gestor-vigilante' }
# La huella sha256 de cada paquete que se acepta, por su nombre. Lo bajado se compara con ella
# antes de abrirlo: si no casa, no se empaqueta. Origen: el campo assets[].digest de la Release
# v3.7.0 de celtidcs/gestor-agentes en la API de GitHub
# (gh api repos/celtidcs/gestor-agentes/releases/tags/v3.7.0), consultado el 2026-12-17 y
# comprobado con sha256sum sobre los dos paquetes bajados. Al cambiar version-del-vigilante.txt
# hay que poner aqui las huellas de la version nueva: sin ellas, el guion para.
$HuellasFijadas = @{
    'gestor-agentes-3.7.0-windows-x86_64.zip'  = '0eaa2dc01318418866a2f3cd22f6448b8fdf2bd0c2e30399a4c5e0c74ff6ed37'
    'gestor-agentes-3.7.0-linux-x86_64.tar.gz' = '035dab2336eb62762f694a869d7b912dd7a49a29d312310b2b52b5c6a5bf85a4'
}
# Lo que se saca del paquete de Gestor Agentes: ruta dentro del paquete y nombre en terceros/.
$Piezas = @(
    @{ Dentro = $Vigilante; Fuera = $Vigilante },
    @{ Dentro = 'documentacion/Licencia.txt'; Fuera = 'Licencia.txt' },
    @{ Dentro = 'LEEME.txt'; Fuera = 'LEEME.txt' }
)

if (-not $HuellasFijadas.ContainsKey($Paquete)) {
    Write-Host "No hay huella fijada para $Paquete en este guion. Anade la de la version $Version (assets[].digest de su Release) antes de empaquetarla."
    exit 1
}

$Destino = Join-Path $Raiz 'terceros/vigilante'
$Trabajo = Join-Path $Raiz 'target/traer-vigilante'
if (Test-Path $Trabajo) { Remove-Item -Recurse -Force $Trabajo }
New-Item -ItemType Directory -Force $Trabajo | Out-Null
New-Item -ItemType Directory -Force $Destino | Out-Null

gh release download "v$Version" --repo $Repositorio --pattern $Paquete --dir $Trabajo --clobber
if ($LASTEXITCODE -ne 0) {
    Write-Host "No se pudo bajar $Paquete de la version v$Version de $Repositorio. Esa version tiene que estar publicada."
    exit 1
}

$Archivo = Join-Path $Trabajo $Paquete
$Huella = (Get-FileHash -Algorithm SHA256 $Archivo).Hash.ToLower()
if ($Huella -ne $HuellasFijadas[$Paquete]) {
    Remove-Item -Recurse -Force $Trabajo
    Write-Host "La huella de $Paquete es $Huella y se esperaba $($HuellasFijadas[$Paquete]). No se empaqueta."
    exit 1
}
$Abierto = Join-Path $Trabajo 'abierto'
New-Item -ItemType Directory -Force $Abierto | Out-Null
if ($Sistema -eq 'windows') {
    Expand-Archive -Path $Archivo -DestinationPath $Abierto -Force
} else {
    tar -xzf $Archivo -C $Abierto
    if ($LASTEXITCODE -ne 0) { Write-Host "No se pudo abrir $Paquete."; exit 1 }
}

foreach ($pieza in $Piezas) {
    $origen = Join-Path (Join-Path $Abierto $Carpeta) $pieza.Dentro
    if (-not (Test-Path -PathType Leaf $origen)) {
        Write-Host "El paquete $Paquete no trae $($pieza.Dentro)."
        exit 1
    }
    Copy-Item -Force $origen (Join-Path $Destino $pieza.Fuera)
}
if ($Sistema -eq 'linux') { chmod +x (Join-Path $Destino $Vigilante) }

Remove-Item -Recurse -Force $Trabajo
Write-Host "Vigilante de Gestor Agentes $Version ($Sistema) en terceros/vigilante/."
exit 0
