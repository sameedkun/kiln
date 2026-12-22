# Kiln's Windows installer on a GitHub Actions runner (ADR 0093 §7): taking over from a build
# in another folder, an upgrade over a running Kiln, and both ways to uninstall.
#   windows-installer.ps1 -Setup <Kiln_x.y.z_x64-setup.exe> -Build <folder with the release programs>
# For a throwaway machine only: it ends by removing everything of Kiln's.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Build
)
$ErrorActionPreference = 'Continue'
if (-not $env:CI) { throw 'this removes Kiln from the machine it runs on: CI only' }
$installed = Join-Path $env:LOCALAPPDATA 'Programs\Kiln'
$state = Join-Path $env:APPDATA 'Kiln'
$local = Join-Path $env:LOCALAPPDATA 'Kiln'
$shims = Join-Path $local 'bin\shims'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Kiln'
$programs = 'kiln-desktop', 'kiln', 'kilnd', 'kiln-supervisor', 'kiln-helper', 'kiln-shim'
$script:failed = 0

function Check($name, [scriptblock] $body) {
    $from = Get-Date
    try { & $body; $word = 'PASS' }
    catch { $word = 'FAIL'; $script:failed++; $why = "$_" }
    Write-Host "$word $name ($([int]((Get-Date) - $from).TotalSeconds) s)"
    if ($word -eq 'FAIL') { ($why -split "`n") | ForEach-Object { Write-Host "     $_" } }
}
# Runs a program and gives its output; its exit code must be 0.
function Run($exe) {
    $out = & $exe @args 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "$exe $args exited with $LASTEXITCODE`:`n$out" }
    $out
}
# Runs the setup or the uninstaller silently and waits for it.
function Silent($exe, $arguments) {
    $process = Start-Process $exe -ArgumentList $arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(300000)) { throw "$exe $arguments didn't end in 5 minutes" }
    if ($process.ExitCode) { throw "$exe $arguments exited with $($process.ExitCode)" }
}
function Wait-For($what, [scriptblock] $test, $seconds = 60) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -gt $until) { throw "after $seconds s, still not: $what" }
        Start-Sleep -Milliseconds 300
    }
}
# Kiln's own programs that run now, by path (not the services they run).
# Each path is read once: a process that ends in between has none the second time.
function Running { @(Get-Process -Name $programs -ErrorAction SilentlyContinue | ForEach-Object { $_.Path } | Where-Object { $_ }) }
function RunningIn($folder) { @(Running | Where-Object { $_.StartsWith("$folder\", 'OrdinalIgnoreCase') }) }
function MailTotal { (Invoke-RestMethod "http://127.0.0.1:$($script:http)/api/v1/messages" -TimeoutSec 5).total }
function OnUserPath($folder = $shims) { ([Environment]::GetEnvironmentVariable('Path', 'User') -split ';') -contains $folder }
# The uninstaller copies itself to TEMP and returns at once, so wait for what it does last.
function Uninstall($arguments) {
    Silent (Join-Path $installed 'uninstall.exe') $arguments
    Wait-For 'the uninstaller done' { -not (Test-Path (Join-Path $installed 'uninstall.exe')) } 180
    Wait-For "$installed gone" { -not (Test-Path $installed) } 10
    # After the folder it still removes the shortcuts, then the Apps & features entry; an
    # install started before it ends would lose its own.
    Wait-For 'the uninstaller''s copy in TEMP ended' { -not (Get-Process -Name 'Un_?', 'Au_' -ErrorAction SilentlyContinue) } 30
    Wait-For 'Kiln gone from Apps & features' { -not (Test-Path $uninstallKey) } 10
}

if ((Test-Path $state) -or (Test-Path $installed)) { throw 'Kiln is already set up here' }

Write-Host '== A build in another folder, in use'
$other = Join-Path $env:RUNNER_TEMP 'kiln-build'
New-Item -ItemType Directory -Force $other | Out-Null
foreach ($name in $programs) { Copy-Item (Join-Path $Build "$name.exe") $other }
Check 'the build runs a service and the daemon, with a mail caught' {
    $out = Run "$other\kiln.exe" service add mailpit
    $smtp = [int][regex]::Match($out, 'smtp 127\.0\.0\.1:(\d+)').Groups[1].Value
    $script:http = [int][regex]::Match($out, 'http 127\.0\.0\.1:(\d+)').Groups[1].Value
    if (-not $smtp -or -not $script:http) { throw "no ports in:`n$out" }
    Send-MailMessage -SmtpServer 127.0.0.1 -Port $smtp -From app@example.test -To you@example.test -Subject 'kept' -Body 'kept' -WarningAction SilentlyContinue
    if ((MailTotal) -ne 1) { throw 'the mail was not caught' }
    Run "$other\kiln.exe" daemon start | Out-Null
    if ((RunningIn $other).Count -lt 2) { throw "running: $(Running)" }
}

Write-Host '== Install'
Check 'a silent install puts the six programs and the uninstaller in Programs\Kiln' {
    Silent $Setup '/S'
    foreach ($name in $programs + 'uninstall') {
        if (-not (Test-Path (Join-Path $installed "$name.exe"))) { throw "$name.exe is missing" }
    }
    $version = [regex]::Match((Split-Path -Leaf $Setup), 'Kiln_(.+)_x64').Groups[1].Value
    $says = (Run "$installed\kiln.exe" --version).Trim()
    if (-not $says.EndsWith($version)) { throw "kiln --version says '$says', the setup is $version" }
    $entry = Get-ItemProperty $uninstallKey
    if ($entry.DisplayVersion -ne $version) { throw "Apps & features says $($entry.DisplayVersion)" }
}
Check 'it took over from the build: nothing runs from there, and the service runs from here' {
    if (RunningIn $other) { throw "still running from the build: $(RunningIn $other)" }
    if (-not (RunningIn $installed)) { throw "nothing runs from $installed" }
    if ((MailTotal) -ne 1) { throw 'the caught mail is gone' }
}

Check 'the kiln command is on the user PATH, as a change in History; setup does not take it for the shims' {
    if (-not (OnUserPath $installed)) { throw "not on the user PATH: $([Environment]::GetEnvironmentVariable('Path', 'User'))" }
    $history = Run "$installed\kiln.exe" history
    if (-not $history.Contains("$installed first on your user PATH")) { throw "not in History:`n$history" }
    $setup = Run "$installed\kiln.exe" --json setup
    if ($setup -notmatch '"shims_on_path":\s*false') { throw "setup says:`n$setup" }
}

Write-Host '== Upgrade over a running Kiln'
Check 'taken off PATH by the user, to see an upgrade leave it off' {
    Run "$installed\kiln.exe" path off --yes | Out-Null
    if (OnUserPath $installed) { throw 'still on the user PATH' }
}
Check 'the app starts, and starts the daemon beside it' {
    Start-Process (Join-Path $installed 'kiln-desktop.exe') -ArgumentList '--background'
    Wait-For 'the app and the daemon running' {
        $now = RunningIn $installed | ForEach-Object { Split-Path -Leaf $_ }
        ($now -contains 'kiln-desktop.exe') -and ($now -contains 'kilnd.exe')
    }
}
Check 'the same setup again stops Kiln first, and the service comes back' {
    $before = (RunningIn $installed).Count
    if ($before -lt 3) { throw "only $before of Kiln's programs ran before it" }
    Silent $Setup '/S'
    $left = RunningIn $installed | ForEach-Object { Split-Path -Leaf $_ }
    if ($left -contains 'kiln-desktop.exe') { throw 'the app ran through the upgrade' }
    if ((MailTotal) -ne 1) { throw 'the service did not come back with its mail' }
    if (OnUserPath $installed) { throw 'the upgrade put kiln back on the user PATH' }
    Run "$installed\kiln.exe" path on --yes | Out-Null
    if (-not (OnUserPath $installed)) { throw 'kiln path on did not put it back' }
}

Write-Host '== Uninstall: programs only'
Check 'a change to this PC, to see it stay: the shims on PATH' {
    Run "$installed\kiln.exe" shims install --yes | Out-Null
    if (-not (OnUserPath)) { throw 'the shims are not on the user PATH' }
}
Check 'the uninstaller removes the programs and stops Kiln; data and changes stay' {
    Uninstall '/S'
    if (Running) { throw "still running: $(Running)" }
    if (Test-Path $uninstallKey) { throw 'still listed in Apps & features' }
    if (-not (Test-Path (Join-Path $state 'state.db'))) { throw 'the state is gone' }
    if (-not (OnUserPath)) { throw 'the shims left the user PATH' }
    if (OnUserPath $installed) { throw 'the deleted programs are still on the user PATH' }
}
Check 'installing again carries on: the service runs, with its mail' {
    Silent $Setup '/S'
    if ((MailTotal) -ne 1) { throw 'the caught mail is gone' }
    if (-not (OnUserPath $installed)) { throw 'kiln is not back on the user PATH' }
}

Write-Host '== Uninstall: everything'
Check 'everything goes: programs, folders, the change to PATH; the mail is kept in the home folder' {
    Uninstall '/S /EVERYTHING'
    if (Running) { throw "still running: $(Running)" }
    foreach ($folder in $state, $local) {
        if (Test-Path $folder) { throw "$folder is still there: $(Get-ChildItem $folder -Recurse -Name | Select-Object -First 10)" }
    }
    if ((OnUserPath) -or (OnUserPath $installed)) { throw 'Kiln is still on the user PATH' }
    if (Test-Path $uninstallKey) { throw 'still listed in Apps & features' }
    $kept = Get-ChildItem $HOME -Directory -Filter 'Kiln data (*' | Get-ChildItem -Recurse -File -Filter 'mailpit.db'
    if (-not $kept) { throw 'no copy of the mail in the home folder' }
}

if ($script:failed) { Write-Host "== $($script:failed) FAILED"; exit 1 }
Write-Host '== ALL PASSED'
