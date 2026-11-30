$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Manifest = Join-Path $Root "Cargo.toml"
$Output = Join-Path $Root "dist/client"

Push-Location $Root
try {
    cargo build --release --locked --manifest-path $Manifest
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }

    New-Item -ItemType Directory -Path $Output -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $Root "target/release/client.exe") `
        -Destination (Join-Path $Output "client.exe") -Force

    Write-Host "Built $Output/client.exe"
    if (Test-Path -LiteralPath (Join-Path $Output "assets")) {
        Write-Warning "dist/client/assets is a legacy PySide6 runtime and is not used by the Rune client."
    }
}
finally {
    Pop-Location
}
