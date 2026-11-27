param(
    [Parameter(Mandatory = $true)]
    [string]$ClientRoot
)

$ErrorActionPreference = "Stop"
$root = [IO.Path]::GetFullPath($ClientRoot)
$distRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "../dist"))
$leaf = Split-Path -Leaf $root
if (-not $root.StartsWith($distRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw "client root is outside dist: $root"
}
if (-not $leaf.StartsWith("client", [StringComparison]::OrdinalIgnoreCase)) {
    throw "unexpected client root name: $leaf"
}
$assets = [IO.Path]::GetFullPath((Join-Path $root "assets"))
$pySide = [IO.Path]::GetFullPath((Join-Path $assets "PySide6"))
if (-not $assets.StartsWith($root + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw "assets directory is outside client root: $assets"
}
if (-not $pySide.StartsWith($assets + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw "PySide6 directory is outside assets: $pySide"
}

function Remove-SafeItem {
    param([Parameter(Mandatory = $true)][string]$Path, [switch]$Recurse)
    $resolved = [IO.Path]::GetFullPath($Path)
    if (-not $resolved.StartsWith($assets + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
        throw "refusing to remove path outside assets: $resolved"
    }
    if (-not (Test-Path -LiteralPath $resolved)) {
        return
    }
    if ($Recurse) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    } else {
        Remove-Item -LiteralPath $resolved -Force
    }
}

# RinUI uses Quick Controls, Layouts, Effects, Shapes and Qt5Compat only.
# Removing designer/type metadata, unused styles and Qt Labs keeps the runtime
# small without changing the component set loaded by the installer.
$allowedQml = @("QtCore", "QtQml", "QtQuick", "Qt5Compat")
Get-ChildItem -LiteralPath (Join-Path $pySide "qml") -Directory |
    Where-Object { $_.Name -notin $allowedQml } |
    ForEach-Object { Remove-SafeItem -Path $_.FullName -Recurse }

$allowedQuick = @("Controls", "Effects", "Layouts", "Shapes", "Templates", "Window")
Get-ChildItem -LiteralPath (Join-Path $pySide "qml/QtQuick") -Directory |
    Where-Object { $_.Name -notin $allowedQuick } |
    ForEach-Object { Remove-SafeItem -Path $_.FullName -Recurse }

$allowedControlStyles = @("Basic", "impl")
Get-ChildItem -LiteralPath (Join-Path $pySide "qml/QtQuick/Controls") -Directory |
    Where-Object { $_.Name -notin $allowedControlStyles } |
    ForEach-Object { Remove-SafeItem -Path $_.FullName -Recurse }

Remove-SafeItem -Path (Join-Path $pySide "qml/QtQuick/Shapes/DesignHelpers") -Recurse
Get-ChildItem -LiteralPath (Join-Path $pySide "qml") -Recurse -File -Filter "*.qmltypes" |
    ForEach-Object { Remove-SafeItem -Path $_.FullName }

foreach ($name in @("qmltooling", "tls", "networkinformation", "platforminputcontexts", "generic")) {
    Remove-SafeItem -Path (Join-Path $pySide "plugins/$name") -Recurse
}
foreach ($name in @("qdirect2d.dll", "qminimal.dll", "qoffscreen.dll")) {
    Remove-SafeItem -Path (Join-Path $pySide "plugins/platforms/$name")
}
foreach ($name in @("qgif.dll", "qicns.dll", "qsvg.dll", "qtga.dll", "qtiff.dll", "qwbmp.dll")) {
    Remove-SafeItem -Path (Join-Path $pySide "plugins/imageformats/$name")
}
Remove-SafeItem -Path (Join-Path $pySide "plugins/iconengines/qsvgicon.dll")
Remove-SafeItem -Path (Join-Path $pySide "plugins/styles/qmodernwindowsstyle.dll")
Remove-SafeItem -Path (Join-Path $pySide "opengl32sw.dll")

$keepTranslations = @(
    "qt_en.qm", "qt_zh_CN.qm",
    "qtbase_en.qm", "qtbase_zh_CN.qm",
    "qtdeclarative_en.qm", "qtdeclarative_zh_CN.qm"
)
Get-ChildItem -LiteralPath (Join-Path $pySide "translations") -File |
    Where-Object { $_.Name -notin $keepTranslations } |
    ForEach-Object { Remove-SafeItem -Path $_.FullName }

$removeFilePatterns = @(
    "^Qt6Quick3D", "^Qt63D", "^Qt6Charts", "^Qt6DataVisualization", "^Qt6Graphs",
    "^Qt6Location", "^Qt6Positioning", "^Qt6Multimedia", "^Qt6SpatialAudio",
    "^Qt6RemoteObjects", "^Qt6Scxml", "^Qt6Sensors", "^Qt6TextToSpeech",
    "^Qt6VirtualKeyboard", "^Qt6Web", "^Qt6Pdf", "^Qt6Test", "^Qt6Bluetooth",
    "^Qt6Nfc", "^Qt6SerialPort", "^Qt6Help", "^Qt6QuickTest",
    "^Qt6QuickControls2FluentWinUI3", "^Qt6QuickControls2Fusion",
    "^Qt6QuickControls2Imagine", "^Qt6QuickControls2Material",
    "^Qt6QuickControls2Universal", "^Qt6QuickControls2Windows",
    "^Qt6QuickControls2Native", "^Qt6QuickNativeStyle",
    "^Qt6QuickParticles", "^Qt6QuickTimeline", "^Qt6QuickVectorImage",
    "^Qt6LabsStyleKit", "^Qt6Labs", "^Qt6StateMachine", "^Qt6QmlDesignSupport",
    "^Qt6QuickDialogs2", "^Qt6QuickShapesDesignHelpers", "^Qt6Concurrent",
    "^Qt6Svg", "^Qt6Sql", "^Qt6Widgets", "^Qt6OpenGLWidgets", "^QtWidgets"
)
Get-ChildItem -LiteralPath $pySide -File |
    Where-Object {
        $name = $_.Name
        @($removeFilePatterns | Where-Object { $name -match $_ }).Count -gt 0
    } |
    ForEach-Object { Remove-SafeItem -Path $_.FullName }

$files = Get-ChildItem -LiteralPath $root -Recurse -File
[PSCustomObject]@{
    Files = $files.Count
    SizeMiB = [Math]::Round((($files | Measure-Object Length -Sum).Sum) / 1MB, 1)
    ClientExeMiB = [Math]::Round((Get-Item -LiteralPath (Join-Path $root "client.exe")).Length / 1MB, 2)
} | Format-List
