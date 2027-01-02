# Kiln's Windows installer on a GitHub Actions runner (ADR 0093 §7): taking over from a build
# in another folder, an upgrade over a running Kiln, Kiln updating itself (ADR 0096), and both
# ways to uninstall.
#   windows-installer.ps1 -Setup <Kiln_x.y.z_x64-setup.exe> -Build <folder with the release programs>
#       -Updates <folder of signed setups installer.yml made> [-Next <folder with a newer Kiln's programs>]
# For a throwaway machine only: it ends by removing everything of Kiln's.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Build,
    [Parameter(Mandatory)] [string] $Updates,
    # Programs of a Kiln whose state has a newer, made-up format. Not for a tag.
    [string] $Next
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
# What there is to see when stopping or uninstalling fails: Kiln's own log of it, what still runs, and
# what is left in its folder.
function Evidence {
    $log = Join-Path $local 'logs\shutdown.log'
    "-- shutdown.log"
    if (Test-Path $log) { Get-Content $log -Tail 40 } else { 'there is none' }
    "-- running"
    Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(kiln|Un_|Au_|php|postgres|mailpit|uninstall)' } |
        ForEach-Object { "$($_.ProcessId) (of $($_.ParentProcessId)) since $($_.CreationDate.ToString('HH:mm:ss')) $($_.CommandLine)" }
    "-- in $installed at $(Get-Date -Format 'HH:mm:ss')"
    Get-ChildItem $installed -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name) $($_.Length)" }
}
# The uninstaller copies itself to TEMP and returns at once: how it ended, that copy knows.
function Uninstall($arguments) {
    try { Uninstall-Now $arguments }
    catch { throw "$_`n$((Evidence) -join "`n")" }
}
function Uninstall-Now($arguments) {
    Silent (Join-Path $installed 'uninstall.exe') $arguments
    $copy = Get-Process -Name 'Un_?', 'Au_' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($copy) {
        $null = $copy.Handle
        if (-not $copy.WaitForExit(180000)) { throw 'the uninstaller still runs after 180 s' }
        # 2: it gave up itself, as when Kiln couldn't be stopped.
        if ($copy.ExitCode) { throw "the uninstaller ended with $($copy.ExitCode)" }
    }
    Wait-For 'the uninstaller done' { -not (Test-Path (Join-Path $installed 'uninstall.exe')) } 10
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

# Kiln said "stopped" while kilnd or the web server was still being started (ADR 0117).
Check 'stopped right after it was opened, sixteen times: nothing of Kiln runs, then or later' {
    # Opening Kiln starts the web server too, if there is one.
    Run "$installed\kiln.exe" web install | Out-Null
    $seen = 0
    foreach ($round in 0..15) {
        $wait = 100 + $round * 200
        Start-Process (Join-Path $installed 'kiln-desktop.exe') -ArgumentList '--background'
        Start-Sleep -Milliseconds $wait
        $out = & "$installed\kiln.exe" shutdown 2>&1 | Out-String
        $code = $LASTEXITCODE
        if ($out -match 'daemon|web server \(PID') { $seen++ }
        foreach ($later in 0, 700) {
            Start-Sleep -Milliseconds $later
            $left = @(Get-Process -Name 'kiln', 'kiln-*', 'kilnd', 'php-cgi' -ErrorAction SilentlyContinue)
            if ($code -or $left) { throw "opened for $wait ms, $later ms after: exit $code, running: $($left.Name -join ', ')`n$out`n$((Evidence) -join "`n")" }
        }
    }
    if ($seen -lt 4) { throw "Kiln was up in only $seen of the rounds: nothing was tried" }
    Run "$installed\kiln.exe" services resume | Out-Null
    if ((MailTotal) -ne 1) { throw 'the service did not come back with its mail' }
}

Write-Host '== Kiln updates itself (ADR 0096)'
function AppIds { @(Get-Process kiln-desktop -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }) }
function Update($kind) { & "$installed\kiln.exe" updates install --from (Join-Path $Updates $kind) --yes 2>&1 | Out-String }
if (Test-Path (Join-Path $Updates 'signed')) {
    # A tag: the released setup itself, signed with the real key. It proves that key and the one
    # in Kiln are a pair; the update itself ran on the pull request and nightly.
    Check 'this release''s signature is one Kiln accepts' {
        $out = Update 'signed'
        if ($LASTEXITCODE -or $out -notmatch 'nothing to do') { throw "exit $LASTEXITCODE`:`n$out" }
    }
} else {
    Check 'the app is open, an editor runs kiln mcp, and a php shim is an old one' {
        Start-Process (Join-Path $installed 'kiln-desktop.exe') -ArgumentList '--background'
        Wait-For 'the app and the daemon running' { (AppIds) -and (Get-Process kilnd -ErrorAction SilentlyContinue) }
        $start = New-Object Diagnostics.ProcessStartInfo "$installed\kiln.exe", 'mcp'
        $start.UseShellExecute = $false
        $start.RedirectStandardInput = $true
        $start.RedirectStandardOutput = $true
        $script:mcp = [Diagnostics.Process]::Start($start)
        Start-Sleep -Seconds 1
        if ($script:mcp.HasExited) { throw 'kiln mcp ended by itself' }
        New-Item -ItemType Directory -Force $shims | Out-Null
        Set-Content (Join-Path $shims 'php.exe') 'an old shim'
    }
    foreach ($kind in 'tampered', 'other-key', 'renamed') {
        Check "a setup that is $kind is refused, and Kiln keeps running" {
            $before = AppIds
            $out = Update $kind
            if (-not $LASTEXITCODE) { throw "it was accepted:`n$out" }
            if ($out -notmatch 'signed by Kiln') { throw "refused for another reason:`n$out" }
            if (Get-Process 'Kiln_*' -ErrorAction SilentlyContinue) { throw 'its setup was started' }
            if (Compare-Object $before (AppIds)) { throw 'the app did not keep running' }
        }
    }
    Check 'a signed one installs over the open Kiln, which opens again with its services' {
        $before = AppIds
        # As kilnd runs it for the app: JSON lines, the confirmation answered.
        $out = & "$installed\kiln.exe" --json --confirmed updates install --from (Join-Path $Updates 'good') 2>&1 | Out-String
        if ($LASTEXITCODE) { throw "exit $LASTEXITCODE`:`n$out" }
        Wait-For 'the app open again' { AppIds | Where-Object { $before -notcontains $_ } } 180
        Wait-For 'the setup ended' { -not (Get-Process 'Kiln_*' -ErrorAction SilentlyContinue) } 60
        Wait-For 'the daemon running' { Get-Process kilnd -ErrorAction SilentlyContinue }
        if ((MailTotal) -ne 1) { throw 'the service did not come back with its mail' }
        foreach ($name in 'kiln', 'kilnd', 'kiln-supervisor', 'kiln-helper', 'kiln-shim') {
            $new = (Get-FileHash (Join-Path $installed "$name.exe")).Hash
            if ($new -ne (Get-FileHash (Join-Path $Build "$name.exe")).Hash) { throw "$name.exe isn't the setup's" }
        }
    }
    Check 'kiln mcp ran through it from the old file; the php shim is the new one' {
        if ($script:mcp.HasExited) { throw 'kiln mcp was stopped' }
        if (-not (Get-ChildItem $installed -Filter '*.old')) { throw 'nothing was moved aside: kiln.exe was not in use, so this checked nothing' }
        $shim = (Get-FileHash (Join-Path $shims 'php.exe')).Hash
        if ($shim -ne (Get-FileHash (Join-Path $installed 'kiln-shim.exe')).Hash) { throw 'the php shim is still the old one' }
        $script:mcp.Kill()
        $script:mcp.WaitForExit()
    }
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

# The state that people have is the one an older Kiln wrote. 0.1.2 is the first public one; its setup
# is as it was released. A new state format is tried here on real data before anybody gets it.
Write-Host '== From the first public Kiln, with data in it'
$oldSetup = Join-Path $env:RUNNER_TEMP 'Kiln_0.1.2_x64-setup.exe'
$projects = Join-Path $env:RUNNER_TEMP 'old projects'
function Known {
    $sites = (Run "$installed\kiln.exe" --json sites).Trim().Split("`n")[-1] | ConvertFrom-Json
    $services = (Run "$installed\kiln.exe" --json service list).Trim().Split("`n")[-1] | ConvertFrom-Json
    @($sites.data.parked | ForEach-Object { "parked $_" }) +
        @($sites.data.sites | ForEach-Object { "site $($_.host) $($_.document_root) $($_.group)" }) +
        @($sites.data.proxies | ForEach-Object { "proxy $($_.host) $($_.target)" }) +
        @($services.data.instances | ForEach-Object { "service $($_.name) $($_.version) $($_.main_port) $($_.enabled)" }) | Sort-Object
}
Check 'Kiln 0.1.2 is installed, with sites, a proxy, a service that caught a mail, and a change to a project' {
    curl.exe -fsSL --max-time 300 -o $oldSetup 'https://github.com/sameedkun/kiln/releases/download/v0.1.2/Kiln_0.1.2_x64-setup.exe'
    $sum = (Get-FileHash $oldSetup -Algorithm SHA256).Hash
    if ($sum -ne 'F3EA01DDAEE043575CCAA50A6864A4CBB1D91535B3A515808CDBAE7E9938A4E7') { throw "another file: $sum" }
    Silent $oldSetup '/S'
    if ((Run "$installed\kiln.exe" --version) -notmatch '0\.1\.2') { throw 'not 0.1.2' }
    foreach ($folder in 'shop\public', 'blog', 'parked\one', 'parked\two') {
        New-Item -ItemType Directory -Force (Join-Path $projects $folder) | Out-Null
        Set-Content (Join-Path $projects "$folder\index.html") 'hello'
    }
    $script:dotenv = Join-Path $projects 'shop\.env'
    [IO.File]::WriteAllText($script:dotenv, "APP_NAME=Shop`nMAIL_MAILER=log`nMAIL_HOST=smtp.example.com`n")
    $out = Run "$installed\kiln.exe" service add mailpit
    $smtp = [int][regex]::Match($out, 'smtp 127\.0\.0\.1:(\d+)').Groups[1].Value
    $script:http = [int][regex]::Match($out, 'http 127\.0\.0\.1:(\d+)').Groups[1].Value
    # Its web page answers a moment before it takes mail.
    foreach ($try in 1..10) {
        try {
            Send-MailMessage -SmtpServer 127.0.0.1 -Port $smtp -From app@example.test -To you@example.test -Subject 'old' -Body 'old' -WarningAction SilentlyContinue -ErrorAction Stop
            break
        } catch { if ($try -eq 10) { throw }; Start-Sleep 1 }
    }
    foreach ($site in 'shop', 'blog') {
        Push-Location (Join-Path $projects $site)
        try { Run "$installed\kiln.exe" link $site | Out-Null } finally { Pop-Location }
    }
    Push-Location (Join-Path $projects 'parked')
    try { Run "$installed\kiln.exe" park | Out-Null } finally { Pop-Location }
    Run "$installed\kiln.exe" proxy app 5173 | Out-Null
    Run "$installed\kiln.exe" group shop 'Client work' | Out-Null
    Run "$installed\kiln.exe" shims install --yes | Out-Null
    Push-Location (Join-Path $projects 'shop')
    try { Run "$installed\kiln.exe" env use mailpit-1 --yes | Out-Null } finally { Pop-Location }
    if ([IO.File]::ReadAllText($script:dotenv) -notmatch 'MAIL_HOST=127\.0\.0\.1') { throw 'the .env was not changed' }
    $script:known = @(Known)
    Write-Host ($script:known -join "`n")
    foreach ($what in 'parked ', 'site shop.test ', 'Client work', 'site two.test ', 'proxy app.test ', 'service mailpit-1 ') {
        if (-not ($script:known -match [regex]::Escape($what))) { throw "no '$what' in what it knows" }
    }
    if ((MailTotal) -ne 1) { throw 'the mail was not caught' }
}
Check 'this Kiln over it knows all of that, and the service runs with its mail' {
    Silent $Setup '/S'
    if ((Run "$installed\kiln.exe" --version) -match '0\.1\.2') { throw 'still 0.1.2' }
    $now = @(Known)
    $different = Compare-Object $script:known $now
    if ($different) { throw "not the same:`n$($different | Format-Table -AutoSize | Out-String -Width 200)" }
    if ((MailTotal) -ne 1) { throw 'the caught mail is gone' }
}
# Between two of the same state format (ADR 0114). When a new format comes, its copy is put back in between.
Check 'and back: programs only removed, 0.1.2 installed again, and it knows all of that still' {
    Uninstall '/S'
    Silent $oldSetup '/S'
    if ((Run "$installed\kiln.exe" --version) -notmatch '0\.1\.2') { throw 'not 0.1.2' }
    $different = Compare-Object $script:known @(Known)
    if ($different) { throw "not the same:`n$($different | Format-Table -AutoSize | Out-String -Width 200)" }
    if ((MailTotal) -ne 1) { throw 'the caught mail is gone' }
}
Check 'this Kiln again' {
    Silent $Setup '/S'
    if ((Run "$installed\kiln.exe" --version) -match '0\.1\.2') { throw 'still 0.1.2' }
}
if ($Next -and (Test-Path $Next)) {
    $env:KILN_MADE_UP_FORMAT = '1'
    Check 'a Kiln with a newer state format over it (ADR 0114): it keeps a copy, and knows all of that' {
        Run "$installed\kiln.exe" shutdown | Out-Null
        foreach ($program in 'kiln.exe', 'kilnd.exe', 'kiln-shim.exe') { Copy-Item (Join-Path $Next $program) $installed -Force }
        # As the installer does after copying the files.
        Run "$installed\kiln.exe" shutdown | Out-Null
        if (Test-Path "$state\before") { throw 'stopping Kiln changed the state' }
        # Not `shims refresh`: when that failed, the first command that upgrades has to do it.
        Run "$installed\kiln.exe" services resume | Out-Null
        $different = Compare-Object $script:known @(Known)
        if ($different) { throw "not the same:`n$($different | Format-Table -AutoSize | Out-String -Width 200)" }
        $script:copy = @(Get-ChildItem "$state\before")
        if ($script:copy.Count -ne 1 -or $script:copy[0].Name -notmatch '^state-9--\d{8}-\d{6}\.db$') { throw "in before: $($script:copy.Name)" }
        if ((Run "$installed\kiln.exe" state info) -notmatch 'Schema version:\s+10') { throw 'not the newer format' }
        if (((& (Join-Path $shims 'php.exe') -v 2>&1 | Out-String) -replace '\s') -notmatch 'noPHPinstalledbyKiln') { throw 'the php shim can not read the newer format' }
        New-Item -ItemType Directory -Force (Join-Path $projects 'late') | Out-Null
        Set-Content (Join-Path $projects 'late\index.html') 'hello'
        Push-Location (Join-Path $projects 'late')
        try { Run "$installed\kiln.exe" link late | Out-Null } finally { Pop-Location }
        Uninstall '/S'
    }
    # The very words of the guide, in both PowerShells, on a folder with a space and a write-ahead log in it.
    $guide = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '..\..\docs\guides\installing.md')) -replace "`r", ''
    $steps = [regex]::Match($guide, '(?s)```powershell\n(   cd "\$env:APPDATA\\Kiln".*?)\n   ```').Groups[1].Value -replace '(?m)^   ', ''
    foreach ($shell in 'powershell', 'pwsh') {
        Check "the guide's step to put the copy in place, in $shell" {
            if ($steps -notmatch 'FullName') { throw "not found in the guide: $steps" }
            $away = Join-Path $env:RUNNER_TEMP "app data $shell"
            New-Item -ItemType Directory -Force $away | Out-Null
            Copy-Item $state (Join-Path $away 'Kiln') -Recurse -Force
            Set-Content (Join-Path $away 'Kiln\state.db-wal') 'left over'
            $script = Join-Path $env:RUNNER_TEMP 'steps.ps1'
            [IO.File]::WriteAllText($script, "$steps`n")
            $was = $env:APPDATA
            # While a program has it open, nothing may change: a copy over it would destroy the newer records.
            $db = Join-Path $away 'Kiln\state.db'
            $newer = (Get-FileHash $db).Hash
            $open = [IO.File]::Open($db, 'Open', 'Read', 'ReadWrite')
            try { $env:APPDATA = $away; $out = & $shell -NoProfile -ExecutionPolicy Bypass -File $script 2>&1 | Out-String } finally { $env:APPDATA = $was; $open.Dispose() }
            if ($out -match 'Done\.') { throw "it says it is done with the file in use: $out" }
            if ((Get-FileHash $db).Hash -ne $newer -or -not (Test-Path "$db-wal")) { throw "it changed a state in use: $out" }
            # The folder it puts things aside in is named to the second.
            Start-Sleep 1
            try { $env:APPDATA = $away; $out = & $shell -NoProfile -ExecutionPolicy Bypass -File $script 2>&1 | Out-String } finally { $env:APPDATA = $was }
            if ($LASTEXITCODE -or $out -notmatch 'Done\.') { throw $out }
            $now = Get-FileHash (Join-Path $away 'Kiln\state.db')
            if ($now.Hash -ne (Get-FileHash $script:copy[0].FullName).Hash) { throw 'state.db is not the copy' }
            if (@(Get-ChildItem (Join-Path $away 'Kiln') -Filter 'state.db*').Count -ne 1) { throw 'something of the newer state is left beside it' }
            $aside = @(Get-ChildItem (Join-Path $away 'Kiln') -Recurse -File | Where-Object { $_.Name -like 'state.db*' -and $_.Directory.Name -like 'set-aside-*' })
            if ($aside.Count -lt 2) { throw 'the newer state was not put aside' }
            # Again, with no copy: nothing moves.
            Remove-Item (Join-Path $away 'Kiln\before') -Recurse
            try { $env:APPDATA = $away; $out = & $shell -NoProfile -ExecutionPolicy Bypass -File $script 2>&1 | Out-String } finally { $env:APPDATA = $was }
            if ($now.Hash -ne (Get-FileHash (Join-Path $away 'Kiln\state.db')).Hash) { throw "without a copy it changed something: $out" }
        }
    }
    Check 'and back by the guide: 0.1.2 knows what was known before the newer one, and the project is as it was' {
        $script = Join-Path $env:RUNNER_TEMP 'steps.ps1'
        $out = & powershell -NoProfile -ExecutionPolicy Bypass -File $script 2>&1 | Out-String
        if ($LASTEXITCODE -or $out -notmatch 'Done\.') { throw $out }
        Silent $oldSetup '/S'
        if ((Run "$installed\kiln.exe" --version) -notmatch '0\.1\.2') { throw 'not 0.1.2' }
        $different = Compare-Object $script:known @(Known)
        if ($different) { throw "not the same:`n$($different | Format-Table -AutoSize | Out-String -Width 200)" }
        if ((MailTotal) -ne 1) { throw 'the caught mail is gone' }
        # Without spaces: PowerShell breaks a program's errors into lines, also inside a word.
        # 0.1.2's setup leaves the newer shims, which say what to do.
        $php = Join-Path $shims 'php.exe'
        if (((& $php -v 2>&1 | Out-String) -replace '\s') -notmatch 'kilnshimsinstall') { throw 'the newer php shim does not say what to do' }
        Run "$installed\kiln.exe" shims install --yes | Out-Null
        if (((& $php -v 2>&1 | Out-String) -replace '\s') -notmatch 'noPHPinstalledbyKiln') { throw 'the php shim still is not 0.1.2''s' }
    }
    $env:KILN_MADE_UP_FORMAT = ''
}
Check 'this Kiln again, and it can undo what 0.1.2 changed in the project' {
    Silent $Setup '/S'
    $change = [regex]::Match((Run "$installed\kiln.exe" history), '#(\d+)[^\n]*\.env').Groups[1].Value
    if (-not $change) { throw 'the change is not in History' }
    Run "$installed\kiln.exe" undo $change --yes | Out-Null
    $text = [IO.File]::ReadAllText($script:dotenv)
    if ($text -ne "APP_NAME=Shop`nMAIL_MAILER=log`nMAIL_HOST=smtp.example.com`n") { throw "the .env is now:`n$text" }
    Uninstall '/S /EVERYTHING'
    if ((Test-Path $state) -or (Test-Path $local)) { throw 'something of Kiln is left' }
}

if ($script:failed) { Write-Host "== $($script:failed) FAILED"; exit 1 }
Write-Host '== ALL PASSED'
