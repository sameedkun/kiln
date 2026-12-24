# Kiln's winget package, on a clean CI runner only (it installs and removes Kiln): validates the
# manifests scripts\winget.ps1 wrote, installs from them, runs them again as an upgrade over an
# open Kiln, and checks what winget and Windows say is installed.
param([Parameter(Mandatory)] [string] $Version)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'this installs and removes Kiln: CI runners only' }
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$manifests = Join-Path $root "target\winget\$Version\manifests\s\sameedkun\Kiln\$Version"
$installed = Join-Path $env:LOCALAPPDATA 'Programs\Kiln'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Kiln'

function Invoke-Winget {
    Write-Host "> winget $args"
    $ErrorActionPreference = 'Continue'
    $out = & winget.exe @args 2>&1 | Out-String
    Write-Host $out
    if ($LASTEXITCODE) { throw "winget $($args[0]) exited with 0x$('{0:X8}' -f $LASTEXITCODE)" }
    $out
}
function Wait-For($what, [scriptblock] $test, $seconds = 60) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -gt $until) { throw "after $seconds s, still not: $what" }
        Start-Sleep -Milliseconds 300
    }
}

if (Test-Path $installed) { throw 'Kiln is already installed here' }
# The runner's winget is older than the manifests Microsoft takes now.
Install-PackageProvider -Name NuGet -Force | Out-Null
Install-Module -Name Microsoft.WinGet.Client -Force -Repository PSGallery
Repair-WinGetPackageManager -Latest -Force
# winget marks a setup from a local manifest as downloaded, and Windows would ask about an
# unsigned one, with nobody here to answer. One from Microsoft's repository is marked trusted.
# Their own test, Tools/SandboxTest.ps1, does the same.
$policy = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Associations'
New-Item -Path $policy -Force | Out-Null
New-ItemProperty -Path $policy -Name ModRiskFileTypes -PropertyType String -Value '.exe' -Force | Out-Null

Invoke-Winget --version | Out-Null
Invoke-Winget settings --enable LocalManifestFiles | Out-Null
Invoke-Winget validate --manifest $manifests | Out-Null

Invoke-Winget install --manifest $manifests --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null
$says = (& "$installed\kiln.exe" --version | Out-String).Trim()
if (-not $says.EndsWith($Version)) { throw "kiln --version says '$says'" }
$entry = Get-ItemProperty $key
if ($entry.DisplayVersion -ne $Version) { throw "Apps & features says $($entry.DisplayVersion)" }
$list = Invoke-Winget list --name Kiln --accept-source-agreements --disable-interactivity
if ($list -notmatch [regex]::Escape($Version)) { throw 'winget list does not show Kiln' }

# What an upgrade runs: the switches of the manifest, over a Kiln that is open.
$text = Get-Content (Join-Path $manifests 'sameedkun.Kiln.installer.yaml') -Raw
$silent = [regex]::Match($text, '(?m)^  Silent: (.+)$').Groups[1].Value.Trim()
$upgrade = [regex]::Match($text, '(?m)^  Upgrade: (.+)$').Groups[1].Value.Trim()
if (-not $silent -or -not $upgrade) { throw 'the installer manifest has no Silent or Upgrade switches' }
Start-Process (Join-Path $installed 'kiln-desktop.exe') -ArgumentList '--background'
Wait-For 'the app running' { Get-Process kiln-desktop -ErrorAction SilentlyContinue }
$before = (Get-Process kiln-desktop).Id
$setup = Join-Path $root "target\winget\$Version\Kiln_${Version}_x64-setup.exe"
$process = Start-Process $setup -ArgumentList "$silent $upgrade" -PassThru
$null = $process.Handle
if (-not $process.WaitForExit(300000)) { throw "the upgrade didn't end in 5 minutes" }
if ($process.ExitCode) { throw "the upgrade exited with $($process.ExitCode)" }
Wait-For 'the app open again after the upgrade' {
    $now = Get-Process kiln-desktop -ErrorAction SilentlyContinue
    $now -and ($now.Id -notcontains $before)
}
Write-Host '== ALL PASSED'

$process = Start-Process (Join-Path $installed 'uninstall.exe') -ArgumentList '/S' -PassThru -Wait
