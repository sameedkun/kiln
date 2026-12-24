# Builds Kiln's Windows installer (ADR 0093): the release programs, then Tauri's NSIS bundle
# with the five command-line programs beside the app.
#
#   powershell -ExecutionPolicy Bypass -File scripts\release.ps1     # into target\release\bundle\nsis
#
# -Tag v0.1.0 also checks that the tag is the version being built. CARGO_TARGET_DIR is
# honoured, so another build can stay out of target\release.
param([string] $Tag = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath([IO.Path]::Combine($root, $env:CARGO_TARGET_DIR)) } else { Join-Path $root 'target' }
# Absolute, so Tauri (run from apps\desktop) builds into the same folder.
$env:CARGO_TARGET_DIR = $target
$triple = 'x86_64-pc-windows-msvc'

# One version in every place that has one (ADR 0093 §3).
$app = Join-Path $root 'apps\desktop'
$cargoVersion = { param($path) [regex]::Match((Get-Content $path -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value }
$versions = [ordered] @{
    'Cargo.toml' = & $cargoVersion (Join-Path $root 'Cargo.toml')
    'apps/desktop/src-tauri/Cargo.toml' = & $cargoVersion (Join-Path $app 'src-tauri\Cargo.toml')
    'apps/desktop/src-tauri/tauri.conf.json' = (Get-Content (Join-Path $app 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
    'apps/desktop/package.json' = (Get-Content (Join-Path $app 'package.json') -Raw | ConvertFrom-Json).version
}
$version = $versions['Cargo.toml']
foreach ($place in $versions.Keys) {
    if ($versions[$place] -ne $version) { throw "$place says $($versions[$place]), Cargo.toml says $version" }
}
if ($Tag -and $Tag -ne "v$version") { throw "the tag is $Tag, but this is version $version" }
# CI's installer check builds a Kiln that trusts its own key (ADR 0096); a release never does.
if ($Tag -and $env:KILN_UPDATE_KEY) { throw 'KILN_UPDATE_KEY is set: a release trusts only its own key' }

# A native program's exit code decides, not what it writes to stderr (cargo's progress).
function Run([scriptblock] $command, [string] $what) {
    $ErrorActionPreference = 'Continue'
    & $command
    if ($LASTEXITCODE) { throw "$what failed ($LASTEXITCODE)" }
}

Push-Location $root
try {
    Run { cargo build --release --locked --workspace --bins } 'cargo build'

    # Tauri's externalBin wants each program named for the target it runs on; the installer
    # puts it beside the app under its own name.
    $binaries = Join-Path $app 'src-tauri\binaries'
    New-Item -ItemType Directory -Force $binaries | Out-Null
    foreach ($name in 'kiln', 'kilnd', 'kiln-supervisor', 'kiln-helper', 'kiln-shim') {
        Copy-Item (Join-Path $target "release\$name.exe") (Join-Path $binaries "$name-$triple.exe") -Force
    }

    Push-Location $app
    try {
        Run { npx tauri build --config src-tauri/tauri.release.conf.json -- --locked } 'tauri build'
    } finally { Pop-Location }

    $setup = Get-Item (Join-Path $target "release\bundle\nsis\Kiln_${version}_x64-setup.exe")
    $hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -Path "$($setup.FullName).sha256" -Value "$hash  $($setup.Name)" -Encoding ascii
    "Built $($setup.FullName) ($([Math]::Round($setup.Length / 1MB, 1)) MB)"
    "SHA-256 $hash"
} finally { Pop-Location }
