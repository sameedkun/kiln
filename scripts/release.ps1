# Builds Kiln's Windows installer (ADR 0093): the release programs, then Tauri's NSIS bundle
# with the five command-line programs beside the app.
#
#   pwsh scripts/release.ps1            # into target\release\bundle\nsis
#
# CARGO_TARGET_DIR is honoured, so an agent's build can stay out of target\release.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath((Join-Path $root $env:CARGO_TARGET_DIR)) } else { Join-Path $root 'target' }
# Absolute, so Tauri (run from apps\desktop) builds into the same folder.
$env:CARGO_TARGET_DIR = $target
# Tauri unpacks its NSIS tools in TEMP and moves them beside the build, which fails across
# drives (os error 17): keep TEMP on the build's drive.
if ([IO.Path]::GetPathRoot($env:TEMP) -ne [IO.Path]::GetPathRoot($target)) {
    $env:TEMP = $env:TMP = (New-Item -ItemType Directory -Force (Join-Path $target 'tmp')).FullName
}
$triple = 'x86_64-pc-windows-msvc'

Push-Location $root
try {
    cargo build --release --locked --workspace --bins
    if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }

    # Tauri's externalBin wants each program named for the target it runs on; the installer
    # puts it beside the app under its own name.
    $binaries = Join-Path $root 'apps\desktop\src-tauri\binaries'
    New-Item -ItemType Directory -Force $binaries | Out-Null
    foreach ($name in 'kiln', 'kilnd', 'kiln-supervisor', 'kiln-helper', 'kiln-shim') {
        Copy-Item (Join-Path $target "release\$name.exe") (Join-Path $binaries "$name-$triple.exe") -Force
    }

    Push-Location (Join-Path $root 'apps\desktop')
    try {
        npx tauri build --config src-tauri/tauri.release.conf.json
        if ($LASTEXITCODE) { throw "tauri build failed ($LASTEXITCODE)" }
    } finally { Pop-Location }

    $setup = Get-ChildItem (Join-Path $target 'release\bundle\nsis') -Filter '*-setup.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
    $hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -Path "$($setup.FullName).sha256" -Value "$hash  $($setup.Name)" -Encoding ascii
    "Built $($setup.FullName)"
    "SHA-256 $hash"
} finally { Pop-Location }
