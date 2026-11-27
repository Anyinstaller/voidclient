$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Venv = Join-Path $Root ".venv"
$Python = Join-Path $Venv "Scripts/python.exe"

if (-not (Test-Path -LiteralPath $Python)) {
    uv venv --python 3.12 $Venv
    if ($LASTEXITCODE -ne 0) { throw "uv venv failed with exit code $LASTEXITCODE" }
}

uv pip install --python $Python -r (Join-Path $Root "requirements-build.txt")
if ($LASTEXITCODE -ne 0) { throw "dependency installation failed with exit code $LASTEXITCODE" }
# RinUI declares the PySide6 meta-package, which would pull WebEngine. The
# installer needs Quick, QML and Win32 integration, but not Qt Widgets.
uv pip install --python $Python --no-deps "RinUI==0.5.0"
if ($LASTEXITCODE -ne 0) { throw "RinUI installation failed with exit code $LASTEXITCODE" }

& $Python -m PyInstaller `
    --noconfirm `
    --onedir `
    --contents-directory "assets" `
    --windowed `
    --icon (Join-Path $Root "band.ico") `
    --name client `
    --distpath (Join-Path $Root "dist") `
    --workpath (Join-Path $Root "build") `
    --specpath (Join-Path $Root "build") `
    --add-data "$Root/voidclient/qml/Main.qml;voidclient/qml" `
    --add-data "$($Venv)/Lib/site-packages/PySide6/qml/Qt5Compat;PySide6/qml/Qt5Compat" `
    --collect-data RinUI `
    --hidden-import PySide6.QtQml `
    --hidden-import PySide6.QtQuick `
    --exclude-module PySide6.QtWidgets `
    (Join-Path $Root "client.py")

if ($LASTEXITCODE -ne 0) {
    throw "PyInstaller failed with exit code $LASTEXITCODE"
}

$ClientRoot = Join-Path $Root "dist/client"
& (Join-Path $Root "tools/prune_runtime.ps1") -ClientRoot $ClientRoot
if ($LASTEXITCODE -ne 0) {
    throw "runtime pruning failed with exit code $LASTEXITCODE"
}

Write-Host "Built $ClientRoot/client.exe"
