# Kiln's services scenario on GitHub Actions Windows runners (ADR 0039 §3, P3-13): snapshot,
# services added and exercised, uninstall, snapshot again, compare. No desktop session and no
# Herd here: those are checked by hand in the Windows VM before a release.
#   windows-services.ps1 -Kiln <path to kiln.exe> -Group <sites | databases | daemon>
# The groups run at once, each on a machine of its own, and each sets up what it needs: a section
# is in one `if (Runs '<group>') { … }`. Every check runs in exactly one of them; the workflow compares
# what ran with windows-services.checks.txt, where a new check has to be added.
# Reuses the VM scenario's helpers (lib.ps1) and snapshot (snapshot.ps1). The runner's image
# may run its own MySQL or PostgreSQL, so the checks read the port Kiln chose instead of
# assuming the usual one: another service on it is a coexistence check for free.
param(
    [Parameter(Mandatory)] [string] $Kiln,
    # `sites` ends with `kiln uninstall --keep-data`, `databases` with `--delete-data`.
    [Parameter(Mandatory)] [ValidateSet('sites', 'databases', 'daemon')] [string] $Group,
    # Kiln's own downloads from an earlier run, checked again by Kiln before it uses one; and where to
    # leave this run's.
    [string] $Downloads
)
$ErrorActionPreference = 'Continue'
$dir = Join-Path $env:RUNNER_TEMP 'kiln-ci'
$log = Join-Path $dir 'scenario.log'
$status = Join-Path $dir 'status'
$vm = Join-Path $PSScriptRoot '..\vm\windows'
New-Item -ItemType Directory -Force $dir | Out-Null
Set-Content $log '' -Encoding utf8
$script:failed = $false
. (Join-Path $vm 'lib.ps1')

# Everything Say writes goes to the job's output as well.
$sayToFile = ${function:Say}
function Say($text) { & $sayToFile $text; Write-Host $text }
# (Another name than the parameter's: PowerShell takes `$group` for `$Group`.)
function Runs($name) { $script:Group -eq $name }
# And each check's name goes to a list.
$checkAlone = ${function:Check}
$ran = Join-Path $dir "checks-$Group.txt"
function Check($desc, [scriptblock] $test) { [IO.File]::AppendAllText($ran, "$desc`n"); & $checkAlone $desc $test }
# What a group needs from another one's sections. It isn't a check, and nothing can be said without it.
function SetUp($what, [scriptblock] $make) {
    $started = Get-Date
    $global:LASTEXITCODE = 0
    try {
        & $make | Out-Null
        Say "     set up: $what ($([int]((Get-Date) - $started).TotalSeconds) s)"
    } catch {
        Say "FAIL set-up of $what`: $_"; Say '== FAILED'; exit 1
    }
}

& (Join-Path $vm 'snapshot.ps1') | Set-Content (Join-Path $dir 'before.txt') -Encoding utf8
if (Select-String -Path (Join-Path $dir 'before.txt') -Pattern 'Kiln present' -Quiet) {
    Say 'FAIL Kiln is already set up here'; exit 2
}
Say "== runner: $((Get-CimInstance Win32_OperatingSystem).Caption)"
Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue |
    Where-Object { $_.LocalPort -in 1025, 3306, 3307, 5432, 6379, 8025 } |
    ForEach-Object { Say "     already listening: $($_.LocalAddress):$($_.LocalPort) (PID $($_.OwningProcess))" }

# The port an add printed: "running as <name>: <role> 127.0.0.1:<port>".
function PortOf($out, $role) { [int][regex]::Match($out, "$role 127\.0\.0\.1:(\d+)").Groups[1].Value }

function MailTotal { (Invoke-RestMethod "http://127.0.0.1:$($script:http)/api/v1/messages" -TimeoutSec 5).total }
# The hosts file isn't touched in CI: curl resolves the sites' names to 127.0.0.1 itself.
$jar = Join-Path $dir 'cookies.txt'
function Page($url, [string[]] $more = @()) {
    $uri = [Uri] $url
    curl.exe -sS -L --max-time 60 -c $jar -b $jar --resolve "$($uri.Host):$($uri.Port):127.0.0.1" @more $url 2>&1 | Out-String
}
function Clean($page) {
    if ($page -match '(Deprecated|Warning|Fatal error|Notice): ') { throw "PHP reported a problem:`n$($page.Substring([Math]::Max(0, $page.IndexOf($Matches[0]) - 200), 600))" }
}
# A client's commands go through files, not a pipe: Windows PowerShell puts a byte-order mark
# in front of what it pipes to a program, and redis-cli reads it as part of the first command.
function Client($instance, $database, $commands) {
    $in = Join-Path $dir 'client-in.txt'; $out = Join-Path $dir 'client-out.txt'
    [IO.File]::WriteAllText($in, $commands + "`n")
    $arguments = @('db', $instance) + @($database | Where-Object { $null -ne $_ })
    # -PassThru and WaitForExit, not -Wait: Windows PowerShell's -Wait throws "the process has
    # exited" when the program ends before it is attached to (I-105).
    $process = Start-Process $Kiln -ArgumentList $arguments -RedirectStandardInput $in `
        -RedirectStandardOutput $out -NoNewWindow -PassThru
    $process.WaitForExit()
    [IO.File]::ReadAllText($out)
}
# Whether only 127.0.0.1 listens for the program `name`, on at least `count` ports.
function OnlyLoopback($name, $count) {
    $listening = Get-NetTCPConnection -State Listen | Where-Object {
        (Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName -eq $name
    }
    if (@($listening).Count -lt $count) { throw "$name listens on $(@($listening).Count) port(s)" }
    $wide = $listening | Where-Object LocalAddress -ne '127.0.0.1'
    if ($wide) { throw "listening beyond loopback: $(($wide | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) -join ', ')" }
}
# Outside $dir, which is uploaded after the run: the app's vendor folder stays out of it.
$projects = Join-Path $env:RUNNER_TEMP 'projects'
New-Item -ItemType Directory -Force $projects | Out-Null
$shop = Join-Path $projects 'shop'
$envFile = Join-Path $shop '.env'
function Php { $exe = Join-Path (Get-ChildItem "$env:LOCALAPPDATA\Kiln\php" -Directory | Select-Object -First 1).FullName 'php.exe'; & $exe @args 2>&1 | Out-String }
function EnvHash { (Get-FileHash $envFile -Algorithm SHA256).Hash }
# Laravel keeps its sessions in the database by default, so a page load reads and writes it.
function ShopPage {
    $page = Page (SiteBase 'shop')
    Clean $page
    if ($page -notmatch 'Laravel') { throw "no Laravel page:`n$($page.Substring(0, [Math]::Min(600, $page.Length)))" }
}
# A page of a site over HTTPS, checked against Kiln's root only; its body also when it is a 503.
function SecurePage($url) {
    $uri = [Uri] $url
    curl.exe -sS --max-time 60 --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" `
        --resolve "$($uri.Host):$($uri.Port):127.0.0.1" $url 2>&1 | Out-String
}
# The process listening on a port, whoever started it.
function ListenerOn($port) { (Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue | Select-Object -First 1).OwningProcess }
function AppOf($site) { ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites | Where-Object { $_.host -eq $site }).app }
# Text as a program's files have it: no byte order mark, which go.mod may not have.
function PlainFile($path, $text) { [IO.File]::WriteAllText($path, $text.Replace("`r`n", "`n")) }
# API version 2 (ADR 0053): the CLI's --json mode, reads through it, and changes as jobs.
function JsonLines($lines) { @($lines | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json }) }
function WaitJob($id) {
    $deadline = (Get-Date).AddSeconds(180)
    do {
        Start-Sleep -Milliseconds 500
        $job = (Kiln daemon call jobs.get ('{\"job\":' + $id + '}')) | ConvertFrom-Json
    } until (-not $job.running -or (Get-Date) -gt $deadline)
    if ($job.running) { throw "job $id still running after 180 s" }
    $job
}
# A test of the real kiln, built with it, on servers of its own run with the programs named here.
function Run-Built([string]$name, [int]$count, [string[]]$only = @()) {
    $test = Get-ChildItem (Join-Path (Split-Path $Kiln) 'deps') -Filter "$name-*.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $test) { throw "$name was not built: cargo test --workspace --test $name --no-run" }
    # Their servers go where the runner's own work is, which is its faster disk.
    $was = $env:TEMP, $env:TMP
    $env:TEMP = $env:TMP = (New-Item -ItemType Directory -Force (Join-Path $env:RUNNER_TEMP 'built')).FullName
    # Kiln runs services without administrator rights, and there only administrators may write.
    icacls $env:TEMP /grant "$($env:USERNAME):(OI)(CI)F" | Out-Null
    # Written as it goes, and ended when it hangs: then the file says where.
    $said = Join-Path $dir "built-$name.txt"
    try {
        $run = Start-Process $test.FullName -ArgumentList (@('--ignored') + $only) -RedirectStandardOutput $said `
            -RedirectStandardError "$said.err" -NoNewWindow -PassThru
        $null = $run.Handle   # or its exit code is gone with it
        $ended = $run.WaitForExit(15 * 60 * 1000)
        if (-not $ended) { taskkill /PID $run.Id /T /F 2>&1 | Out-Null; $global:LASTEXITCODE = 0 }
    } finally { $env:TEMP, $env:TMP = $was }
    $out = (Get-Content $said, "$said.err" -Raw -ErrorAction SilentlyContinue) -join "`n"
    if (-not $ended) { throw "it was still running after 15 minutes:`n$out" }
    # So many, no fewer: a test that was renamed or isn't ignored any more would be left out without a word.
    if ($run.ExitCode -ne 0 -or $out -notmatch "result: ok\. $count passed; 0 failed") {
        # Only a failure's last lines are shown, and a test's end doesn't say why.
        $lines = $out -split "`r?`n"
        $why = foreach ($n in 0..($lines.Count - 1)) { if ($lines[$n] -match 'panicked at') { $lines[$n..($n + 2)] } }
        throw "$out`n$((@($why) | Select-Object -First 8) -join "`n")"
    }
}
# Kiln's web server answers on port 80, or the next free one.
function SiteBase($name) {
    $port = (& $Kiln --json settings | Select-Object -Last 1 | ConvertFrom-Json).data.http.port
    if (-not $port) { throw 'kiln settings gives no port for the web server' }
    "http://$name.test:$port/"
}
# A site over HTTPS, wherever it leads, as a browser would.
function SecureSite($name) {
    $url = [regex]::Match((Kiln sites), "https://$([regex]::Escape($name))\.test[^\s]*").Value
    if (-not $url) { return "no HTTPS address for $name.test" }
    $uri = [Uri] $url
    curl.exe -sS -L --max-time 60 -c $jar -b $jar --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" `
        --resolve "$($uri.Host):$($uri.Port):127.0.0.1" $url 2>&1 | Out-String
}

# Made in one group's checks, and in the others' set-up.
$script:smtp = 0; $script:http = 0; $script:redisPort = 0
function Add-Mailpit {
    $out = Kiln service add mailpit
    $script:smtp = PortOf $out 'smtp'; $script:http = PortOf $out 'http'
    $out
}
function Send-Mail {
    Send-MailMessage -SmtpServer 127.0.0.1 -Port $script:smtp -From app@example.test -To you@example.test `
        -Subject 'from CI' -Body 'hello from kiln' -WarningAction SilentlyContinue -ErrorAction Stop
}
function Add-Redis {
    $out = Kiln service add redis
    $script:redisPort = PortOf $out 'redis'
    $out
}
function Start-Web {
    Kiln php install 8.5
    Kiln web install | Out-Null
    Kiln web start | Out-Null
}
function New-Shop { Kiln new shop --path $projects --db mysql-8.4 }
function Get-Reverb {
    Push-Location $shop
    # -W: Laravel 13 locks guzzlehttp/psr7 3.x, and Reverb 1.12 still needs 2.x (ADR 0047).
    try { $out = Php "$env:LOCALAPPDATA\Kiln\bin\composer.phar" require laravel/reverb -W --no-interaction }
    finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) {
        throw (($out -split "`n" | Where-Object { $_ -match 'Problem|^\s+- ' } | Select-Object -First 8) -join "`n")
    }
}
function Add-Reverb {
    # The app's own keys, as `php artisan install:broadcasting --reverb` writes them.
    Add-Content $envFile "`nREVERB_APP_ID=kiln`nREVERB_APP_KEY=kiln-key`nREVERB_APP_SECRET=kiln-secret`n" -Encoding ascii
    Kiln service add reverb --project $shop
}

$cache = Join-Path $env:LOCALAPPDATA 'Kiln\downloads'
if ($Downloads -and (Test-Path $Downloads)) {
    New-Item -ItemType Directory -Force $cache | Out-Null
    Copy-Item (Join-Path $Downloads '*') $cache -Force
    Say "     $(@(Get-ChildItem $cache -File).Count) downloads kept from an earlier run"
}
# Before Kiln's cache is emptied, by a check or by the uninstall.
function Save-Downloads {
    if (-not $Downloads -or -not (Test-Path $cache)) { return }
    New-Item -ItemType Directory -Force $Downloads | Out-Null
    Get-ChildItem $cache -File | Where-Object { $_.Extension -ne '.partial' } | Copy-Item -Destination $Downloads -Force
}

if (-not (Runs 'databases')) {
    # The services first and the CA after them, as pages of services added later are HTTPS only.
    SetUp 'mailpit-1 with a mail' { Add-Mailpit; Send-Mail; if ((MailTotal) -ne 1) { throw 'the mail was not caught' } }
    SetUp 'mysql-8.4' { Kiln service add mysql --version 8.4 }
    SetUp 'mariadb-11.8' { Kiln service add mariadb --version 11.8 }
    SetUp 'postgres-18' { Kiln service add postgres }
    SetUp 'redis-8.10' { Add-Redis }
    SetUp 'PHP 8.5, the web server and the CA' { Start-Web; Kiln ca init }
}
if (Runs 'daemon') {
    # One of each kind, for the checks that end them all and count who comes back; with Meilisearch below.
    SetUp 'redis-8.8, a second one of a kind' { Kiln service add redis --version 8.8 }
    SetUp 'rustfs-1' { Kiln service add rustfs }
    SetUp 'mongodb-9' { Kiln service add mongodb }
    SetUp 'a Laravel app on mysql-8.4, with Reverb' { New-Shop; ShopPage; Get-Reverb; Add-Reverb }
    SetUp 'a second mail, and a second site asked' { Send-Mail; Page (SiteBase 'mailpit'); if ((MailTotal) -ne 2) { throw 'the mail was not caught' } }
    # As a team's project has it: `kiln init` of a copy sets up what it lists.
    SetUp 'its kiln.toml' { PlainFile (Join-Path $shop 'kiln.toml') "[services]`nmysql = `"8.4`"`nredis = `"8.10`"`n" }
    # mailpit, mysql, mariadb, postgres, two of redis, rustfs, mongodb, reverb and meilisearch.
    $inDaemon = 10
}

if (Runs 'databases') {
Say '== Mailpit'
Check 'service add mailpit: downloaded, checked, running on loopback' {
    $out = Add-Mailpit
    Expect 'running as mailpit-1' $out
    if (-not $script:smtp -or -not $script:http) { throw "no ports in:`n$out" }
    Expect "mailpit.test proxies to http://127.0.0.1:$($script:http)" $out   # its inbox as a site (ADR 0044)
}
Check 'a service of the user''s own (ADR 0110): defined from a file, run from its own folder, told from a stranger, and one bad file stops no other' {
    # Mailpit again, from a folder that isn't Kiln's: any program would do.
    $own = Join-Path $dir 'own-tools'
    New-Item -ItemType Directory -Force $own | Out-Null
    Copy-Item (Get-ChildItem "$env:LOCALAPPDATA\Kiln\services\bin\mailpit" -Recurse -Filter 'kiln-mailpit.exe' | Select-Object -First 1).FullName (Join-Path $own 'postbox.exe')
    $file = Join-Path $own 'postbox.toml'
    $text = @"
name = "Postbox"
program = '$own\postbox.exe'
args = ["--smtp", "127.0.0.1:{port}", "--listen", "127.0.0.1:{port.http}", "--database", "{data}/mail.db"]
[ports]
main = 26025
http = 29025
[dotenv]
MAIL_PORT = "{port}"
"@
    [IO.File]::WriteAllText($file, $text)
    # Shown and asked first: without a yes, nothing is kept.
    & $Kiln --json service define $file | Out-Null
    $global:LASTEXITCODE = 0
    if (Test-Path "$env:APPDATA\Kiln\services\postbox.toml") { throw 'kept without a yes' }
    Expect 'a service of your own' (Kiln service define $file --yes)
    Expect 'postbox' (Kiln service catalog)
    Expect 'is running as postbox' (Kiln service add postbox)
    $web = curl.exe -sS -o NUL -w '%{http_code}' --max-time 20 http://127.0.0.1:29025/
    if ($web -ne '200') { throw "its page answered $web" }
    # Its port is held by a program outside Kiln's folder, and it is Kiln's all the same.
    Expect 'Restarted postbox' (Kiln service restart postbox)
    $row = (Kiln service list) -split "`n" | Where-Object { $_ -like 'postbox *' }
    if ($row -notmatch 'running' -or $row -match 'not running') { throw "listed as: $row" }
    try {
        # A file that is wrong: what runs goes on, also when another service is started again.
        [IO.File]::WriteAllText("$env:APPDATA\Kiln\services\postbox.toml", 'name = 1')
        $was = (Get-Process postbox).Id
        Kiln service restart mailpit-1 | Out-Null
        if ((Get-Process postbox).Id -ne $was) { throw 'another service''s restart touched it' }
        # Started anew it is left out, with the reason, and the others run.
        Kiln service stop postbox | Out-Null
        $out = & $Kiln service start postbox 2>&1 | Out-String
        if ($LASTEXITCODE -eq 0 -or $out -notmatch 'line 1' -or $out -notmatch 'not started: postbox') { throw "a file that can't be read: $out" }
        $global:LASTEXITCODE = 0
        $row = (Kiln service list) -split "`n" | Where-Object { $_ -like 'mailpit-1 *' }
        if ($row -match 'not running') { throw "it stopped another: $row" }
        [IO.File]::WriteAllText("$env:APPDATA\Kiln\services\postbox.toml", $text)
        Expect 'Running: postbox' (Kiln service start postbox)
        # In capitals too, by which Windows finds the same file (I-155).
        foreach ($name in 'postbox', 'POSTBOX') {
            $out = & $Kiln service undefine $name --yes 2>&1 | Out-String
            if ($LASTEXITCODE -eq 0) { throw "forgotten while one is there: $out" }
        }
        # Another version would leave the one that runs without its program (I-155).
        [IO.File]::WriteAllText($file, "version = `"2`"`n$text")
        $out = & $Kiln service define $file --yes 2>&1 | Out-String
        if ($LASTEXITCODE -eq 0 -or $out -notmatch 'runs version local') { throw "changed under a running one: $out" }
        $global:LASTEXITCODE = 0
    } finally {
        # Left behind, it would fail the checks that count services.
        [IO.File]::WriteAllText("$env:APPDATA\Kiln\services\postbox.toml", $text)
        Kiln service remove postbox --delete-data | Out-Null
    }
    Expect 'Forgot postbox' (Kiln service undefine postbox --yes)
}
Check 'the page of a service of the user''s own (I-160): it takes no site''s name, and goes when its file has none any more' {
    $own = Join-Path $dir 'own-pages'
    $parked = Join-Path $own 'parked'
    New-Item -ItemType Directory -Force (Join-Path $parked 'postroom') | Out-Null
    [IO.File]::WriteAllText((Join-Path $parked 'postroom\index.html'), 'the parked one')
    Copy-Item (Get-ChildItem "$env:LOCALAPPDATA\Kiln\services\bin\mailpit" -Recurse -Filter 'kiln-mailpit.exe' | Select-Object -First 1).FullName (Join-Path $own 'postroom.exe')
    function SayHow($kind, $more, $ports = "main = 26027`nhttp = 29027") {
        $file = Join-Path $own "$kind.toml"
        $http = ($ports -split "`n")[1].Split(' ')[0]
        [IO.File]::WriteAllText($file, "name = `"Postroom`"`nprogram = '$own\postroom.exe'`nargs = ['--smtp', '127.0.0.1:{port}', '--listen', '127.0.0.1:{port.$http}', '--database', '{data}/mail.db']`n$more`n[ports]`n$ports`n")
        $out = & $Kiln service define $file --yes 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        $out
    }
    function Page($name) { ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.proxies | Where-Object { $_.host -eq "$name.test" }).target }
    try {
        # Windows gives no file such a name, and a stop command by its name alone isn't found.
        Expect 'for a device' (SayHow 'nul' '')
        Expect 'begins with {program}' (SayHow 'postroom' "stop = ['postroom', 'stop']")
        # A parked project's name is taken, as a linked one's: said before, and left alone.
        Kiln park $parked | Out-Null
        Expect 'postroom.test is your site in' (SayHow 'postroom' "web = 'http'")
        Expect 'postroom.test is already taken' (Kiln service add postroom)
        if (Page 'postroom') { throw 'it took the name of a parked site' }
        Kiln service remove postroom --delete-data | Out-Null
        Kiln unpark $parked | Out-Null
        # Now it is free.
        Kiln service add postroom | Out-Null
        if ((Page 'postroom') -notlike '*:29027*') { throw "its page: $(Page 'postroom')" }
        # Its port has another name, and so another number: the page follows with the next start.
        SayHow 'postroom' "web = 'inbox'" "main = 26027`ninbox = 29127" | Out-Null
        Kiln service restart postroom | Out-Null
        if ((Page 'postroom') -notlike '*:29127*') { throw "its page after its port was renamed: $(Page 'postroom')" }
        SayHow 'postroom' '' "main = 26027`ninbox = 29127" | Out-Null
        Kiln service restart postroom | Out-Null
        if (Page 'postroom') { throw "a page it has no more: $(Page 'postroom')" }
        # A proxy of the user's own under that name, to another port of it, is theirs.
        Kiln proxy postroom http://127.0.0.1:26027 | Out-Null
        Kiln service restart postroom | Out-Null
        Kiln service port postroom main=26127 | Out-Null
        if ((Page 'postroom') -notlike '*:26027*') { throw "the user's own proxy was touched: $(Page 'postroom')" }
        Kiln unproxy postroom | Out-Null
        # A restart of everything counts as its next start too, whatever is asked for by name.
        SayHow 'postroom' "web = 'inbox'" "main = 26027`ninbox = 29127" | Out-Null
        Kiln service restart postroom | Out-Null
        SayHow 'postroom' "web = 'mails'" "main = 26027`nmails = 29227" | Out-Null
        Kiln services down | Out-Null
        Kiln services up | Out-Null
        if ((Page 'postroom') -notlike '*:29227*') { throw "its page after all were started: $(Page 'postroom')" }
        SayHow 'postroom' '' "main = 26027`ninbox = 29127" | Out-Null
        Kiln service restart postroom | Out-Null
        # And without a start in between, when it is removed.
        SayHow 'postroom' "web = 'inbox'" "main = 26027`ninbox = 29127" | Out-Null
        Kiln service restart postroom | Out-Null
        if (-not (Page 'postroom')) { throw 'it has a page again, and no name' }
        SayHow 'postroom' '' "main = 26027`ninbox = 29127" | Out-Null
        Kiln service remove postroom --delete-data | Out-Null
        if (Page 'postroom') { throw "left behind: $(Page 'postroom')" }
    } finally {
        & $Kiln service remove postroom --delete-data 2>&1 | Out-Null
        & $Kiln service undefine postroom --yes 2>&1 | Out-Null
        & $Kiln unpark $parked 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
}
Check 'a mail sent over SMTP is caught (Mailpit''s API counts 1)' {
    Send-Mail
    if ((MailTotal) -ne 1) { throw "Mailpit has $(MailTotal) message(s)" }
}
Check 'service stop closes its ports; start brings it back with its mail' {
    Kiln service stop mailpit-1 | Out-Null
    if (Test-NetConnection 127.0.0.1 -Port $script:http -InformationLevel Quiet -WarningAction SilentlyContinue) {
        throw 'still answering after stop'
    }
    Kiln service start mailpit-1 | Out-Null
    if ((MailTotal) -ne 1) { throw 'the caught mail is gone after a restart' }
}
}

if (Runs 'databases') {
Say '== Ports next to other programs (ADR 0037)'
Check 'a second instance moves off the first one''s ports and says whose they are' {
    # With --json, as the app runs it: the steps after the download show (P4C-01).
    $out = Kiln --json service add mailpit --name mail-two
    Expect '{"text":"Setting up its data folder","type":"step"}' $out
    Expect '{"text":"Starting mail-two","type":"step"}' $out
    Expect "used by Kiln's mailpit-1" $out
    Expect 'mailpit.test is already taken' $out
    Kiln service remove mail-two --delete-data | Out-Null
    if ((Kiln sites) -notmatch 'mailpit.test') { throw 'removing mail-two took mailpit-1''s site' }
}
Check 'service data-folder: a new service is made in the folder chosen, the others stay (ADR 0092 §5)' {
    $chosen = Join-Path $dir 'Kiln data'
    Expect 'New services keep their data in' (Kiln service data-folder $chosen)
    Kiln service add mailpit --name mail-three | Out-Null
    if (-not (Test-Path (Join-Path $chosen 'mail-three\mail-three.log'))) { throw "mail-three isn't in $chosen" }
    if (Test-Path "$env:LOCALAPPDATA\Kiln\services\mail-three") { throw 'mail-three has a folder in services too' }
    if (-not (Test-Path "$env:LOCALAPPDATA\Kiln\services\mailpit-1\data")) { throw 'mailpit-1 moved' }
    Kiln service remove mail-three --delete-data | Out-Null
    if (Test-Path (Join-Path $chosen 'mail-three')) { throw 'remove --delete-data left mail-three''s folder' }
    if (-not (Test-Path $chosen)) { throw 'remove deleted the chosen folder itself' }
    Kiln service data-folder --default | Out-Null
    Expect 'Kiln\services' (Kiln service data-folder)
    # A folder for one service only, as the Add dialog's Change… gives.
    $once = Join-Path $dir 'One off'
    Kiln service add mailpit --name mail-four --data-folder $once | Out-Null
    if (-not (Test-Path (Join-Path $once 'mail-four\mail-four.log'))) { throw "mail-four isn't in $once" }
    Kiln service remove mail-four --delete-data | Out-Null
}
Kiln service stop mailpit-1 | Out-Null
$squatter = Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile', '-Command',
    "`$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $($script:smtp)); `$l.Start(); Start-Sleep 300"
Start-Sleep -Seconds 2
Check 'service start refuses a port another program took, naming it' {
    $out = (& $Kiln service start mailpit-1 2>&1 | ForEach-Object { "$_" }) -join "`n"
    if ($LASTEXITCODE -eq 0) { throw "it started:`n$out" }
    if ($out -notmatch "mailpit-1 can't start: port $($script:smtp) \(smtp\) is used by .*powershell.exe") { throw "no holder named:`n$out" }
    $global:LASTEXITCODE = 0
}
Check 'kiln doctor warns about the instance' {
    $out = (& $Kiln doctor 2>&1 | ForEach-Object { "$_" }) -join "`n"
    if ($out -notmatch "mailpit-1 can't run: port $($script:smtp) \(smtp\)") { throw "no warning:`n$out" }
    $global:LASTEXITCODE = 0
}
Stop-Process -Id $squatter.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 1
Check 'service start works once the other program is gone' {
    Kiln service start mailpit-1 | Out-Null
    if ((MailTotal) -ne 1) { throw 'Mailpit is not back with its mail' }
}
}

if (Runs 'databases') {
Say '== MySQL and MariaDB (ADR 0038)'
function Sql($instance, $statement) { ($statement | & $Kiln db $instance 2>&1 | ForEach-Object { "$_" }) -join "`n" }
$script:mysqlPort = 0
Check 'service add mysql --version 8.4: from Oracle, set up and running on loopback' {
    $out = Kiln service add mysql --version 8.4
    Expect 'running as mysql-8.4' $out
    $script:mysqlPort = PortOf $out 'mysql'
}
Check 'service add mariadb --version 11.8: beside it, on another port' {
    $out = Kiln service add mariadb --version 11.8
    Expect 'running as mariadb-11.8' $out
    if ((PortOf $out 'mysql') -eq $script:mysqlPort) { throw "same port as mysql-8.4:`n$out" }
}
Check 'neither keeps a binary log (I-114)' {
    foreach ($name in 'mysql-8.4', 'mariadb-11.8') {
        $value = Sql $name 'SELECT CONCAT(''log_bin='', @@GLOBAL.log_bin);'
        if ($value -notmatch 'log_bin=(0|OFF)') { throw "${name}: $value" }
    }
}
Check 'only loopback listens on their ports (no X plugin on 33060)' {
    $ours = (Kiln service list) -split "`n" | ForEach-Object { [regex]::Match($_, '127\.0\.0\.1:(\d+)').Groups[1].Value } | Where-Object { $_ }
    $wide = Get-NetTCPConnection -State Listen | Where-Object {
        "$($_.LocalPort)" -in $ours -and $_.LocalAddress -ne '127.0.0.1' -and
        (Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName -like 'kiln-*'
    }
    if ($wide) { throw "listening beyond loopback: $(($wide | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) -join ', ')" }
    if (Get-NetTCPConnection -State Listen -LocalPort 33060 -ErrorAction SilentlyContinue | Where-Object { (Get-Process -Id $_.OwningProcess).ProcessName -eq 'kiln-mysqld' }) {
        throw 'the X plugin is listening'
    }
}
foreach ($instance in 'mysql-8.4', 'mariadb-11.8') {
    Check "kiln db $instance`: a database, a table, a row" {
        $out = Sql $instance "CREATE DATABASE kiln_ci; CREATE TABLE kiln_ci.t (v VARCHAR(20)); INSERT INTO kiln_ci.t VALUES ('kept'); SELECT v FROM kiln_ci.t;"
        Expect 'kept' $out
    }
}
Check 'data survives a restart' {
    Kiln service restart mysql-8.4 | Out-Null
    Expect 'kept' (Sql 'mysql-8.4' 'SELECT v FROM kiln_ci.t;')
}
Check 'data that was kept runs again as a new service (ADR 0111): a copy, the folder as it was, and never while it runs' {
    $data = "$env:LOCALAPPDATA\Kiln\services\mysql-8.4\data"
    $out = & $Kiln service add mysql --name mysql-again --from-data $data 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -or $out -notmatch 'which runs') { throw "a running one's data: $out" }
    $global:LASTEXITCODE = 0
    Kiln service stop mysql-8.4 | Out-Null
    $before = (Get-FileHash (Join-Path $data 'ibdata1')).Hash
    Expect 'has a copy of' (Kiln service add mysql --name mysql-again --from-data $data)
    Expect 'kept' (Sql 'mysql-again' 'SELECT v FROM kiln_ci.t;')
    if ((Get-FileHash (Join-Path $data 'ibdata1')).Hash -ne $before) { throw 'the kept folder changed' }
    $out = & $Kiln service add mariadb --name wrong --from-data $data 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -or $out -notmatch 'data of MySQL') { throw "MySQL's data as MariaDB's: $out" }
    $global:LASTEXITCODE = 0
    Kiln service remove mysql-again --delete-data | Out-Null
    Kiln service start mysql-8.4 | Out-Null
    Expect 'kept' (Sql 'mysql-8.4' 'SELECT v FROM kiln_ci.t;')
}
Check 'a stop shuts it down cleanly (its own log says so), and start brings it back' {
    Kiln service stop mariadb-11.8 | Out-Null
    $out = Kiln service logs mariadb-11.8 --lines 8
    if ($out -notmatch 'Shutdown complete') { throw "no clean shutdown in:`n$out" }
    Kiln service start mariadb-11.8 | Out-Null
    Expect 'kept' (Sql 'mariadb-11.8' 'SELECT v FROM kiln_ci.t;')
}
}

if (Runs 'databases') {
Say '== PostgreSQL (ADR 0040)'
function Psql($instance, $database, $statement) {
    ($statement | & $Kiln db $instance $database 2>&1 | ForEach-Object { "$_" }) -join "`n"
}
$script:pgPort = 0
# The runner runs elevated, which PostgreSQL refuses: this passes only if services run
# without administrator rights (ADR 0040 §3).
Check 'service add postgres --version 17: from EDB, set up and running on loopback' {
    $out = Kiln service add postgres --version 17
    Expect 'running as postgres-17' $out
    $script:pgPort = PortOf $out 'postgres'
}
Check 'service add postgres (18): beside it, on another port' {
    $out = Kiln service add postgres
    Expect 'running as postgres-18' $out
    if ((PortOf $out 'postgres') -eq $script:pgPort) { throw "same port as postgres-17:`n$out" }
}
Check 'PostgreSQL listens on 127.0.0.1 only and runs without administrator rights' {
    $listening = Get-NetTCPConnection -State Listen | Where-Object {
        (Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName -eq 'kiln-postgres'
    }
    if (-not $listening) { throw 'kiln-postgres listens nowhere' }
    $wide = $listening | Where-Object LocalAddress -ne '127.0.0.1'
    if ($wide) { throw "listening beyond loopback: $(($wide | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) -join ', ')" }
}
foreach ($instance in 'postgres-17', 'postgres-18') {
    Check "kiln db $instance`: a database, a table, a row" {
        Psql $instance $null 'CREATE DATABASE kiln_ci;' | Out-Null
        $out = Psql $instance 'kiln_ci' "CREATE TABLE t (v text); INSERT INTO t VALUES ('kept'); SELECT v FROM t;"
        Expect 'kept' $out
    }
}
Check 'PostgreSQL data survives a restart' {
    Kiln service restart postgres-18 | Out-Null
    Expect 'kept' (Psql 'postgres-18' 'kiln_ci' 'SELECT v FROM t;')
}
Check 'a stop shuts PostgreSQL down cleanly (its log says so), and start brings it back' {
    Kiln service stop postgres-17 | Out-Null
    $out = Kiln service logs postgres-17 --lines 8
    if ($out -notmatch 'database system is shut down') { throw "no clean shutdown in:`n$out" }
    Kiln service start postgres-17 | Out-Null
    Expect 'kept' (Psql 'postgres-17' 'kiln_ci' 'SELECT v FROM t;')
}
}

if (Runs 'databases') {
Say '== phpMyAdmin and Adminer (ADR 0043)'
Check 'php install 8.5 (with phpredis, ADR 0072), web install and web start (plain HTTP, for the tools)' {
    Expect 'Added phpredis' (Start-Web)
}
$script:pma = ''; $script:adminer = ''
Check 'tool add phpmyadmin: from phpmyadmin.net, served as pma.test' {
    $out = Kiln tool add phpmyadmin
    Expect 'Linked pma.test' $out
    $script:pma = [regex]::Match($out, 'URL: (\S+)').Groups[1].Value
    if (-not $script:pma) { throw "no URL in:`n$out" }
}
Check 'tool add adminer: from GitHub, served as adminer.test' {
    $out = Kiln tool add adminer
    $script:adminer = [regex]::Match($out, 'URL: (\S+)').Groups[1].Value
    if (-not $script:adminer) { throw "no URL in:`n$out" }
}
Check 'both are listed as tools, not projects, so the app shows them with the proxies' {
    $sites = (@(& $Kiln --json sites) | Select-Object -Last 1 | ConvertFrom-Json).data.sites
    foreach ($pair in ('pma.test', 'phpmyadmin'), ('adminer.test', 'adminer')) {
        $site = $sites | Where-Object { $_.host -eq $pair[0] }
        if ($site.tool.name -ne $pair[1]) { throw "$($pair[0]): $($site | ConvertTo-Json -Depth 4)" }
    }
}
Check 'phpMyAdmin opens logged in, with Kiln''s MySQL and MariaDB instances, on PHP 8.5' {
    $page = Page $script:pma
    Clean $page
    foreach ($name in 'mysql-8.4', 'mariadb-11.8') { Expect $name $page }
    if ($page -match 'name="pma_password"') { throw 'it shows a login form' }
    $databases = Page "$($script:pma)index.php?route=/server/databases&server=1"
    Clean $databases
    Expect 'kiln_ci' $databases
}
Check 'Adminer lists Kiln''s instances and logs in to PostgreSQL without a password' {
    Remove-Item $jar -ErrorAction SilentlyContinue
    $form = Page $script:adminer
    Clean $form
    foreach ($name in 'mysql-8.4', 'mariadb-11.8', 'postgres-18') { Expect $name $form }
    # As a browser does: the login form's CSRF token goes back with it.
    $token = [regex]::Match($form, "name='token' value='([^']+)'").Groups[1].Value
    if (-not $token) { throw 'no token in the login form' }
    $page = Page $script:adminer @('--data-urlencode', 'auth[server]=postgres-18', '--data-urlencode', 'auth[db]=',
        '--data-urlencode', "token=$token")
    Clean $page
    if ($page -notmatch 'kiln_ci') {
        $heading = [regex]::Match($page, '<h2>(.*?)</h2>').Groups[1].Value
        $error = [regex]::Match($page, "class='error'>(.*?)</div>").Groups[1].Value
        throw "no kiln_ci; heading: $heading; error: $error"
    }
}
Check 'mailpit.test serves the inbox through Kiln''s web server, with its mail' {
    $page = Page (SiteBase 'mailpit')
    Expect 'Mailpit' $page
    $api = Page "$(SiteBase 'mailpit')api/v1/messages" | ConvertFrom-Json
    if ($api.total -ne 1) { throw "the inbox through mailpit.test has $($api.total) message(s)" }
}
Check 'service port mailpit-1 http=8125: mailpit.test follows it' {
    Expect 'mailpit.test now proxies to http://127.0.0.1:8125' (Kiln service port mailpit-1 http=8125)
    $script:http = 8125
    $api = Page "$(SiteBase 'mailpit')api/v1/messages" | ConvertFrom-Json
    if ($api.total -ne 1) { throw "the inbox through mailpit.test has $($api.total) message(s)" }
}
# HTTPS with Kiln's CA. A runner can't answer Windows' trust dialog, so curl is given Kiln's
# root certificate instead: the chain the browser would check, without trusting it.
Check 'https://mailpit.test: the inbox over HTTPS, with a certificate from Kiln''s CA' {
    Kiln ca init | Out-Null
    Kiln secure mailpit | Out-Null
    $url = [regex]::Match((Kiln sites), 'https://mailpit\.test[^\s]*').Value
    if (-not $url) { throw "no HTTPS URL in:`n$(Kiln sites)" }
    $uri = [Uri] $url
    $page = curl.exe -sS --max-time 60 --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" `
        --resolve "$($uri.Host):$($uri.Port):127.0.0.1" "$($url.TrimEnd('/'))/api/v1/messages" 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "curl couldn't verify or reach it:`n$page" }
    if (($page | ConvertFrom-Json).total -ne 1) { throw "the inbox over HTTPS answered:`n$page" }
    # The site doctor asks it over HTTPS too, trusting only Kiln's root (ADR 0081): a proxy
    # site gets only that check.
    $doctor = Kiln doctor mailpit
    if ($doctor -notmatch 'https://mailpit\.test\S* answers [23]\d\d') { throw "kiln doctor mailpit:`n$doctor" }
    Expect '0 problem(s)' $doctor
}
}

if (Runs 'databases') {
Say '== pgAdmin, on request (ADR 0071)'
Check 'service add pgadmin: from PostgreSQL 18''s zip, on loopback, its own settings, Kiln''s servers listed' {
    $out = Kiln service add pgadmin
    Expect 'running as pgadmin-9' $out
    # Its own libpq, not the runner's system PostgreSQL on PATH (P4D-01: a PC without one).
    $pgHome = "$env:LOCALAPPDATA\Kiln\services\bin\pgadmin\9.18\pgAdmin 4"
    if (-not (Test-Path "$pgHome\runtime\libpq.dll")) { throw 'its libpq.dll was not unpacked' }
    # And it loads with nothing of the runner's on PATH: its PostgreSQL driver imported as the
    # launcher does it, with PATH cut to System32 (the runner's own PostgreSQL hid I-99).
    $probe = Join-Path $dir 'psycopg-probe.py'
    Set-Content $probe -Encoding ascii -Value @"
import os
runtime = r'$pgHome\runtime'
os.environ['PATH'] = runtime + os.pathsep + r'C:\Windows\System32'
os.add_dll_directory(runtime)
import psycopg
print('psycopg', psycopg.pq.__impl__, psycopg.pq.version())
"@
    $saved = $env:PATH
    try { $env:PATH = 'C:\Windows\System32'; $loaded = & "$pgHome\python\kiln-pgadmin.exe" $probe 2>&1 | Out-String } finally { $env:PATH = $saved }
    if ($loaded -notmatch 'psycopg (c|python|binary) \d+') { throw "its PostgreSQL driver didn't load on its own:`n$loaded" }
    $port = PortOf $out 'http'
    $deadline = (Get-Date).AddSeconds(150)
    do { Start-Sleep -Seconds 3; $page = SecureSite 'pgadmin' } until ($page -match '<title>\s*pgAdmin' -or (Get-Date) -gt $deadline)
    if ($page -notmatch '<title>\s*pgAdmin') { throw "no pgAdmin page:`n$($page.Substring(0, [Math]::Min(400, $page.Length)))`n$(Kiln service logs pgadmin-9)" }
    $listening = @(Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue)
    if (-not $listening -or ($listening | Where-Object { $_.LocalAddress -ne '127.0.0.1' })) { throw "listens on: $($listening.LocalAddress -join ', ')" }
    Expect 'Kiln: servers loaded' (Kiln service logs pgadmin-9)
    $servers = Get-Content "$env:LOCALAPPDATA\Kiln\services\pgadmin-9\data\servers.json" -Raw | ConvertFrom-Json
    if ($servers.Servers.'1'.Name -notmatch '^postgres-') { throw "servers.json: $($servers | ConvertTo-Json -Depth 4)" }
    if (Test-Path "$env:APPDATA\pgAdmin") { throw 'it wrote to %APPDATA%\pgAdmin, another pgAdmin''s settings' }
    Kiln service remove pgadmin-9 --delete-data | Out-Null
    if ((Kiln sites) -match 'pgadmin.test') { throw 'pgadmin.test is still served after removing it' }
}
}

if (Runs 'databases') {
    # What the sections below look at: a project that uses these servers.
    SetUp 'a Laravel app on mysql-8.4' { New-Shop; ShopPage }
}

if (Runs 'databases') {
Say '== Redis (ADR 0041)'
Check 'service add redis: from redis-windows, running on loopback' {
    $out = Add-Redis
    Expect 'running as redis-8.10' $out
}
Check 'service add redis --version 8.8: beside it, on another port' {
    $out = Kiln service add redis --version 8.8
    Expect 'running as redis-8.8' $out
    if ((PortOf $out 'redis') -eq $script:redisPort) { throw "same port as redis-8.10:`n$out" }
}
Check 'Redis listens on 127.0.0.1 only' {
    $listening = Get-NetTCPConnection -State Listen | Where-Object {
        (Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName -eq 'kiln-redis'
    }
    if (@($listening).Count -lt 2) { throw "kiln-redis listens on $(@($listening).Count) port(s)" }
    $wide = $listening | Where-Object LocalAddress -ne '127.0.0.1'
    if ($wide) { throw "listening beyond loopback: $(($wide | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) -join ', ')" }
}
Check 'kiln db redis-8.10: keys in database 0 and 1 stay apart' {
    Client 'redis-8.10' $null 'SET where zero' | Out-Null
    Client 'redis-8.10' 1 'SET where one' | Out-Null
    Expect 'zero' (Client 'redis-8.10' $null 'GET where')
    Expect 'one' (Client 'redis-8.10' 1 'GET where')
}
# Laravel's cache (database 1) uses Lua scripts; Garnet ran them in database 0 (I-75).
Check 'a Lua script run in database 1 acts on database 1' {
    Client 'redis-8.10' 1 "EVAL `"return redis.call('SET', KEYS[1], ARGV[1])`" 1 lua kept" | Out-Null
    Expect 'kept' (Client 'redis-8.10' 1 'GET lua')
    $zero = Client 'redis-8.10' $null 'EXISTS lua'
    if ($zero.Trim() -ne '0') { throw "the script wrote to database 0: $zero" }
}
Check 'Redis data survives a restart (saved at shutdown)' {
    Kiln service restart redis-8.10 | Out-Null
    Expect 'kept' (Client 'redis-8.10' 1 'GET lua')
}
Check 'a stop shuts Redis down cleanly (its log says so)' {
    Kiln service stop redis-8.8 | Out-Null
    $out = Kiln service logs redis-8.8 --lines 8
    if ($out -notmatch 'ready to exit, bye bye') { throw "no clean shutdown in:`n$out" }
    Kiln service start redis-8.8 | Out-Null
}
}

if (Runs 'daemon') {
Say '== Meilisearch (ADR 0042)'
$script:meili = 0
Check 'service add meilisearch: from GitHub, running on loopback' {
    $out = Kiln service add meilisearch
    Expect 'running as meilisearch-1' $out
    $script:meili = PortOf $out 'http'
}
Check 'Meilisearch listens on 127.0.0.1 only' { OnlyLoopback 'kiln-meilisearch' 1 }
function Meili($method, $path, $body) {
    $params = @{ Method = $method; Uri = "http://127.0.0.1:$($script:meili)$path"; TimeoutSec = 10 }
    if ($body) { $params.Body = $body; $params.ContentType = 'application/json' }
    Invoke-RestMethod @params
}
function MeiliTask($task) {
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 300
        $state = (Meili GET "/tasks/$($task.taskUid)").status
    } while ($state -in 'enqueued', 'processing' -and (Get-Date) -lt $deadline)
    if ($state -ne 'succeeded') { throw "task $($task.taskUid): $state" }
}
Check 'a document is indexed and found' {
    MeiliTask (Meili POST '/indexes/books/documents' '[{"id": 1, "title": "kept by kiln"}]')
    $hits = (Meili POST '/indexes/books/search' '{"q": "kept"}').hits
    if ($hits.Count -ne 1 -or $hits[0].title -ne 'kept by kiln') { throw "hits: $($hits | ConvertTo-Json -Compress)" }
}
Check 'Meilisearch data survives a restart' {
    Kiln service restart meilisearch-1 | Out-Null
    $hits = (Meili POST '/indexes/books/search' '{"q": "kept"}').hits
    if ($hits.Count -ne 1) { throw "hits after the restart: $($hits.Count)" }
}
}

if (Runs 'sites') {
Say '== RustFS (ADR 0042)'
$script:s3 = 0; $script:console = 0
Check 'service add rustfs: from GitHub, running on loopback' {
    $out = Kiln service add rustfs
    Expect 'running as rustfs-1' $out
    $script:s3 = PortOf $out 's3'; $script:console = PortOf $out 'console'
}
Check 'RustFS listens on 127.0.0.1 only (S3 and console)' { OnlyLoopback 'kiln-rustfs' 2 }
Check 'rustfs.test serves its web console (P4D-05)' {
    # Kiln's CA is set up by now, so it's served over HTTPS: its URL as `kiln sites` gives it.
    $url = [regex]::Match((Kiln sites), 'https?://rustfs\.test[^\s]*').Value
    if (-not $url) { throw "no rustfs.test in:`n$(Kiln sites)" }
    $script:consoleUrl = $url
    $uri = [Uri] $url
    # RustFS sends a browser from / to /rustfs/console/ by its own address; Kiln's proxy makes
    # that redirect relative, so the browser stays on rustfs.test (curl would fail to leave it,
    # as only rustfs.test is resolved).
    $page = curl.exe -sS -L --max-time 30 -A 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Edge/130' -w "`nlanded at %{url_effective}" --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" --resolve "$($uri.Host):$($uri.Port):127.0.0.1" $url 2>&1 | Out-String
    if ($page -notmatch '<title>RustFS' -or $page -notmatch 'landed at https?://rustfs\.test(:\d+)?/rustfs/console/') { throw "no console page at $($url):`n$($page.Substring(0, [Math]::Min(300, $page.Length)))`n$(($page -split "`n")[-1])" }
}
Check 'a request the console signs for rustfs.test passes through the proxy (I-107)' {
    # The console signs its S3 calls for the name in the browser; a proxy that hands RustFS
    # 127.0.0.1:<port> as Host makes every one fail (SignatureDoesNotMatch, so no sign-in).
    $uri = [Uri] $script:consoleUrl
    $sha = [Security.Cryptography.SHA256]::Create()
    $hex = { param($bytes) -join ($bytes | ForEach-Object { $_.ToString('x2') }) }
    $hmac = { param([byte[]] $key, $text) ([Security.Cryptography.HMACSHA256]::new($key)).ComputeHash([Text.Encoding]::UTF8.GetBytes($text)) }
    $now = [DateTime]::UtcNow; $date = $now.ToString('yyyyMMdd'); $stamp = $now.ToString("yyyyMMdd'T'HHmmss'Z'")
    $payload = & $hex $sha.ComputeHash([byte[]] @())
    $canonical = "GET`n/`n`nhost:$($uri.Authority)`nx-amz-content-sha256:$payload`nx-amz-date:$stamp`n`nhost;x-amz-content-sha256;x-amz-date`n$payload"
    $scope = "$date/us-east-1/s3/aws4_request"
    $toSign = "AWS4-HMAC-SHA256`n$stamp`n$scope`n$(& $hex $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($canonical)))"
    $key = [Text.Encoding]::UTF8.GetBytes('AWS4rustfsadmin')
    foreach ($part in $date, 'us-east-1', 's3', 'aws4_request') { $key = & $hmac $key $part }
    $signature = & $hex (& $hmac $key $toSign)
    $status = curl.exe -sS -o NUL -w '%{http_code}' --max-time 15 --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" --resolve "$($uri.Host):$($uri.Port):127.0.0.1" -H "x-amz-date: $stamp" -H "x-amz-content-sha256: $payload" -H "Authorization: AWS4-HMAC-SHA256 Credential=rustfsadmin/$scope, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=$signature" "$($uri.Scheme)://$($uri.Authority)/" 2>&1 | Out-String
    if ($status.Trim() -ne '200') { throw "a signed ListBuckets through $($uri.Authority): $status" }
}
# One S3 request, signed with AWS Signature Version 4 and the credentials Kiln sets.
function S3($method, $path, [byte[]] $body = @()) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $hex = { param($bytes) -join ($bytes | ForEach-Object { $_.ToString('x2') }) }
    $hmac = { param([byte[]] $key, $text) ([Security.Cryptography.HMACSHA256]::new($key)).ComputeHash([Text.Encoding]::UTF8.GetBytes($text)) }
    $now = [DateTime]::UtcNow; $date = $now.ToString('yyyyMMdd'); $stamp = $now.ToString("yyyyMMdd'T'HHmmss'Z'")
    $hostPort = "127.0.0.1:$($script:s3)"; $payload = & $hex $sha.ComputeHash($body)
    $canonical = "$method`n$path`n`nhost:$hostPort`nx-amz-content-sha256:$payload`nx-amz-date:$stamp`n`nhost;x-amz-content-sha256;x-amz-date`n$payload"
    $scope = "$date/us-east-1/s3/aws4_request"
    $toSign = "AWS4-HMAC-SHA256`n$stamp`n$scope`n$(& $hex $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($canonical)))"
    $key = [Text.Encoding]::UTF8.GetBytes('AWS4rustfsadmin')
    foreach ($part in $date, 'us-east-1', 's3', 'aws4_request') { $key = & $hmac $key $part }
    $signature = & $hex (& $hmac $key $toSign)
    $headers = @{
        'x-amz-date' = $stamp; 'x-amz-content-sha256' = $payload
        Authorization = "AWS4-HMAC-SHA256 Credential=rustfsadmin/$scope, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=$signature"
    }
    $params = @{ Method = $method; Uri = "http://$hostPort$path"; Headers = $headers; TimeoutSec = 10; UseBasicParsing = $true }
    if ($body.Length) { $params.Body = $body }
    Invoke-WebRequest @params
}
# An object's text: Windows PowerShell gives a text response as a string, anything else as bytes.
function S3Text($path) {
    $content = (S3 GET $path).Content
    if ($content -is [byte[]]) { [Text.Encoding]::UTF8.GetString($content) } else { $content }
}
Check 'a bucket is made, an object stored and read back' {
    S3 PUT '/kiln-ci' | Out-Null
    S3 PUT '/kiln-ci/hello.txt' ([Text.Encoding]::UTF8.GetBytes('kept by kiln')) | Out-Null
    $read = S3Text '/kiln-ci/hello.txt'
    if ($read -ne 'kept by kiln') { throw "read back: $read" }
}
Check 'the console answers' {
    $status = (Invoke-WebRequest "http://127.0.0.1:$($script:console)/" -UseBasicParsing -TimeoutSec 10).StatusCode
    if ($status -ne 200) { throw "status $status" }
}
Check 'RustFS data survives a restart' {
    Kiln service restart rustfs-1 | Out-Null
    $read = S3Text '/kiln-ci/hello.txt'
    if ($read -ne 'kept by kiln') { throw "read back: $read" }
}
}

if (Runs 'databases') {
Say '== MongoDB (ADR 0042)'
Check 'service add mongodb: from MongoDB, with mongosh, running on loopback' {
    $out = Kiln service add mongodb
    Expect 'running as mongodb-9' $out
    Expect 'mongosh-2.14.1-win32-x64.zip' $out
}
Check 'MongoDB listens on 127.0.0.1 only' { OnlyLoopback 'kiln-mongod' 1 }
Check 'kiln db mongodb-9: a document in, the same document out' {
    $out = Client 'mongodb-9' 'kiln_ci' "db.t.insertOne({ v: 'kept by kiln' }); print('found: ' + db.t.findOne().v)"
    Expect 'found: kept by kiln' $out
}
Check 'a stop shuts MongoDB down through mongosh (its log says so), and its data survives' {
    Kiln service stop mongodb-9 | Out-Null
    $out = Kiln service logs mongodb-9 --lines 30
    if ($out -notmatch 'Now exiting') { throw "no clean shutdown in:`n$out" }
    Kiln service start mongodb-9 | Out-Null
    Expect 'found: kept by kiln' (Client 'mongodb-9' 'kiln_ci' "print('found: ' + db.t.findOne().v)")
}
Check 'mongosh left nothing outside Kiln''s folders and sent no usage data' {
    foreach ($d in "$env:APPDATA\mongodb", "$env:LOCALAPPDATA\mongodb") {
        if (Test-Path $d) { throw "$d exists" }
    }
}
}

if (Runs 'sites') {
Say '== A Laravel app wired to Kiln''s services (ADR 0045)'
Check 'kiln new shop --db mysql-8.4: created, its .env pointed at MySQL, migrated there' {
    $out = New-Shop
    Expect 'Created the database shop on mysql-8.4' $out
    Expect 'now points at mysql-8.4' $out
    $count = Client 'mysql-8.4' 'shop' 'SELECT COUNT(*) FROM migrations;'
    if ($count -notmatch '(?m)^\s*[1-9]') { throw "no migrations on mysql-8.4:`n$count" }
    # Its own address, not artisan serve's (I-153).
    $address = (SiteBase 'shop').TrimEnd('/')
    if ((Get-Content (Join-Path $projects 'shop\.env') -Raw) -notmatch "(?m)^APP_URL=$([regex]::Escape($address))\s*$") { throw "APP_URL isn't $address" }
}
Check 'the app serves pages on MySQL 8.4' { ShopPage }
Check 'kiln init (ADR 0080): a clone without vendor, .env or its storage link set up on MySQL and served; a second run has nothing to do; kiln doctor <site> (ADR 0081) finds what it lacks first, and nothing after' {
    # As a clone from Git has it: no vendor, node_modules, .env or storage link.
    $clone = Join-Path $projects 'cloned'
    robocopy $shop $clone /E /XJ /NFL /NDL /NJH /NJS /XD vendor node_modules /XF .env | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed ($LASTEXITCODE)" }
    $global:LASTEXITCODE = 0
    try {
        # The site doctor on the bare clone (a folder Kiln doesn't serve yet): problems, each
        # pointing at kiln init; exit code 1.
        $before = & $Kiln doctor $clone 2>&1 | Out-String
        if ($LASTEXITCODE -ne 1) { throw "kiln doctor <clone> exited $LASTEXITCODE, not 1:`n$before" }
        $global:LASTEXITCODE = 0
        foreach ($finding in '.env is missing', 'vendor/ is missing', 'kiln init ','Kiln doesn''t serve this folder') { Expect $finding $before }
        $out = Kiln init $clone --db mysql-8.4 --no-build --yes
        foreach ($step in 'composer install --no-interaction', 'Wrote .env from .env.example', 'php artisan key:generate', 'Created the database cloned', 'php artisan migrate --force', 'php artisan storage:link', 'Set up: ') { Expect $step $out }
        if ($out -match 'npm (ci|install|run)') { throw "--no-build ran npm:`n$out" }
        $count = Client 'mysql-8.4' 'cloned' 'SELECT COUNT(*) FROM migrations;'
        if ($count -notmatch '(?m)^\s*[1-9]') { throw "no migrations on mysql-8.4:`n$count" }
        $page = Page (SiteBase 'cloned')
        if ($page -notmatch 'Laravel') { throw "no Laravel page:`n$($page.Substring(0, [Math]::Min(600, $page.Length)))" }
        # Set up: nothing fails (exit code 0); the database and the answer are found.
        $after = Kiln doctor cloned
        foreach ($finding in 'APP_KEY is set', "Composer's packages are installed", "cloned on Kiln's mysql-8.4", 'answers 200', '0 problem(s)') { Expect $finding $after }
        $json = & $Kiln --json doctor cloned | Select-Object -Last 1 | ConvertFrom-Json
        if (-not ($json.data.findings | Where-Object { $_.area -eq 'answer' -and $_.status -eq 'ok' })) { throw "no answer finding in the JSON:`n$($json | ConvertTo-Json -Depth 5)" }
        Expect 'nothing to do' (Kiln init $clone --no-build --yes)
    } finally {
        & $Kiln unlink cloned 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $clone
    }
}
Check 'kiln domain (ADR 0083): another name serves the site and goes again; APP_URL follows kiln secure and unsecure on the site''s own name only' {
    $names = Join-Path $projects 'names'
    New-Item -ItemType Directory -Force $names | Out-Null
    Set-Content (Join-Path $names 'index.php') -Encoding ascii -Value '<?php echo "names-site:" . $_SERVER["HTTP_HOST"];'
    Set-Content (Join-Path $names '.env') -Encoding ascii -Value "APP_NAME=Names`nAPP_URL=http://names.test`n"
    $envFile = Join-Path $names '.env'
    try {
        Kiln link names --path $names | Out-Null
        Expect 'extra-names.test is another name for names.test now' (Kiln domain add names extra-names)
        Expect 'extra-names.test  (Kiln)' (Kiln domain list names)
        $page = Page (SiteBase 'extra-names')
        if ($page -notmatch 'names-site:extra-names\.test') { throw "extra-names.test answered:`n$page" }
        $site = ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites | Where-Object { $_.host -eq 'names.test' })
        if (-not ($site.aliases | Where-Object { $_.host -eq 'extra-names.test' -and $_.from -eq 'kiln' })) { throw "no aliases in the sites JSON: $($site | ConvertTo-Json -Depth 4)" }
        $refused = & $Kiln domain add names shop 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect 'shop.test is already a site' $refused

        # HTTPS on: APP_URL follows on the site's own name, journaled.
        $out = Kiln secure names
        $op = [regex]::Match($out, 'APP_URL in its \.env follows: (https://names\.test\S*) \(undo with `kiln undo (\d+)`\)')
        if (-not $op.Success) { throw "APP_URL didn't follow:`n$out" }
        if ((Get-Content $envFile -Raw) -notmatch "APP_URL=$([regex]::Escape($op.Groups[1].Value))") { throw ".env after secure:`n$(Get-Content $envFile -Raw)" }
        Expect 'APP_URL=http://names.test' ((Kiln unsecure names) + (Get-Content $envFile -Raw))
        # An APP_URL on another address is left alone.
        Set-Content $envFile -Encoding ascii -Value "APP_URL=https://names.example.com`n"
        Expect 'another address: left as it is' (Kiln secure names)
        if ((Get-Content $envFile -Raw).Trim() -ne 'APP_URL=https://names.example.com') { throw 'an APP_URL on another address was changed' }
        Kiln unsecure names | Out-Null

        Expect 'extra-names.test is no longer a name of names.test' (Kiln domain remove names extra-names)
        Expect 'no other names' (Kiln domain list names)
    } finally {
        & $Kiln domain remove names extra-names 2>&1 | Out-Null
        & $Kiln unlink names 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $names
    }
}
Check 'kiln migrate sites (ADR 0101): the parked folder, link, secured site with its PHP and proxy of a made-up Herd are served; a second run changes nothing; --undo takes them back' {
    $desk = Join-Path $dir 'herd'
    $valet = Join-Path $desk 'home\.config\herd\config\valet'
    foreach ($folder in "$desk\code\bakery", "$desk\code\clinic", "$desk\far", "$valet\Sites", "$valet\Nginx") { New-Item -ItemType Directory -Force $folder | Out-Null }
    foreach ($site in 'code\bakery', 'code\clinic', 'far') {
        Set-Content "$desk\$site\index.php" -Encoding ascii -Value '<?php echo "herd-site:", basename(__DIR__), ":", $_SERVER["HTTP_HOST"], ":", PHP_VERSION;'
    }
    Set-Content "$desk\code\bakery\.env" -Encoding ascii -Value 'APP_URL=https://bakery.test'
    $links = @{ 'api.bakery' = "$desk\code\bakery"; 'library' = "$desk\far" }
    foreach ($name in $links.Keys) { New-Item -ItemType Junction -Path "$valet\Sites\$name" -Target $links[$name] | Out-Null }
    Set-Content "$valet\config.json" -Encoding ascii -Value (ConvertTo-Json @{ tld = 'test'; paths = @("$valet\Sites", "$desk\code") })
    $line = ((& $Kiln --json php list | Select-Object -Last 1 | ConvertFrom-Json).data.versions[0].version -split '\.')[0..1]
    $own = "    listen 127.0.0.1:443 ssl;", "    fastcgi_pass `"`$herd_sock_$($line -join '')`";"
    Set-Content "$valet\Nginx\bakery.test.conf" -Encoding ascii -Value $own
    Set-Content "$valet\Nginx\api.bakery.test.conf" -Encoding ascii -Value $own
    Set-Content "$valet\Nginx\inbox.test.conf" -Encoding ascii -Value '# valet stub: proxy.valet.conf', '    listen 127.0.0.1:80;', "    proxy_pass http://127.0.0.1:$($script:http);"
    $theirs = { (Get-ChildItem $desk -Recurse -File | Sort-Object FullName | ForEach-Object { "$($_.FullName) $((Get-FileHash $_.FullName).Hash)" }) -join "`n" }
    $before = & $theirs
    $sites = { (& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data }
    $was = (& $sites) | ConvertTo-Json -Depth 6
    $profileWas = $env:USERPROFILE
    try {
        $env:USERPROFILE = "$desk\home"
        $out = Kiln migrate sites --plan
        Expect 'goes on to http://127.0.0.1' $out
        if (((& $sites) | ConvertTo-Json -Depth 6) -ne $was) { throw '--plan changed the sites' }
        $out = Kiln migrate sites --yes
        Expect 'inbox.test: done.' $out

        $page = Page (SiteBase 'clinic')
        if ($page -notmatch 'herd-site:clinic:clinic\.test') { throw "clinic.test answered:`n$page" }
        $page = Page (SiteBase 'library')
        if ($page -notmatch 'herd-site:far:library\.test') { throw "library.test answered:`n$page" }
        if (((Page "$(SiteBase 'inbox')api/v1/messages") | ConvertFrom-Json).total -lt 1) { throw 'inbox.test is not the mail catcher' }
        $bakery = (& $sites).sites | Where-Object { $_.host -eq 'bakery.test' }
        if ($bakery.php.pinned -ne ($line -join '.')) { throw "bakery.test's PHP: $($bakery.php | ConvertTo-Json)" }
        if (-not ($bakery.aliases | Where-Object { $_.host -eq 'api.bakery.test' })) { throw 'api.bakery.test is not a name of bakery.test' }
        foreach ($name in 'bakery', 'api.bakery') {
            $uri = [Uri] ((& $sites).sites | Where-Object { $_.host -eq "$name.test" }).url
            if ($uri.Scheme -ne 'https') { throw "${uri}: not HTTPS" }
            $page = curl.exe -sS --max-time 60 --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" `
                --resolve "$($uri.Host):$($uri.Port):127.0.0.1" "$uri" 2>&1 | Out-String
            if ($page -notmatch "herd-site:bakery:$name\.test") { throw "$uri answered:`n$page" }
        }

        Expect 'There is nothing left to bring over.' (Kiln migrate sites)
        Kiln migrate sites --undo --yes | Out-Null
        $now = (& $sites) | ConvertTo-Json -Depth 6
        if ($now -ne $was) { throw "not as before, after --undo:`n$now" }
        if ((& $theirs) -ne $before) { throw 'a file of Herd or of a project changed' }
    } finally {
        & $Kiln migrate sites --undo --yes 2>&1 | Out-Null
        $env:USERPROFILE = $profileWas
        $global:LASTEXITCODE = 0
        # The junctions themselves, not what they lead to.
        foreach ($name in $links.Keys) { cmd /c rmdir "$valet\Sites\$name" }
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $desk
    }
}
Check 'kiln group shop "Acme Corp" (ADR 0074): in the sites list with its group, then out of it' {
    Expect 'shop.test is in the group Acme Corp' (Kiln group shop 'Acme Corp')
    $site = ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites | Where-Object { $_.host -eq 'shop.test' })
    if ($site.group -ne 'Acme Corp') { throw "group: $($site.group)" }
    Expect 'shop.test is in no group now' (Kiln group shop)
    $refused = (& $Kiln group nosuchsite Acme 2>&1 | Out-String)
    $global:LASTEXITCODE = 0
    Expect "doesn't serve nosuchsite.test" $refused
}
Check 'kiln share shop (ADR 0076): a trycloudflare.com address that serves the site, and nothing new on the network' {
    $before = @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalAddress -notin '127.0.0.1', '::1' } | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" })
    try {
        $out = Kiln share shop
        $url = [regex]::Match($out, 'https://[a-z0-9.-]+\.trycloudflare\.com').Value
        if (-not $url) { throw "no address in:`n$out" }
        # Kiln's side: cloudflared is connected to Cloudflare.
        $id = ((& $Kiln --json service list | Select-Object -Last 1 | ConvertFrom-Json).data.instances | Where-Object { $_.kind -eq 'tunnel' }).name
        $deadline = (Get-Date).AddSeconds(30)
        do { Start-Sleep -Seconds 1; $log = Kiln service logs $id --lines 200 } until ($log -match 'Registered tunnel connection' -or (Get-Date) -gt $deadline)
        Expect 'Registered tunnel connection' $log
        # Cloudflare's side: it publishes the name, usually in seconds, on some days after
        # several minutes (I-113). Its own server is asked, as a resolver asked too early
        # remembers "no such name". Published, it must serve the site; not yet, it's a warning.
        $server = (Resolve-DnsName trycloudflare.com -Type NS -DnsOnly -ErrorAction SilentlyContinue | Where-Object NameHost | Select-Object -First 1).NameHost
        $there = { param($name) [bool](Resolve-DnsName $name -Type A -Server $server -DnsOnly -ErrorAction SilentlyContinue) }
        $published = -not $server -or -not (& $there 'api.trycloudflare.com')   # can't ask it: just try the address
        $deadline = (Get-Date).AddSeconds(90)
        while (-not $published -and (Get-Date) -lt $deadline) {
            Start-Sleep -Seconds 2
            $published = & $there ([uri] $url).Host
        }
        if ($published) {
            $deadline = (Get-Date).AddSeconds(120)
            do { Start-Sleep -Seconds 3; $page = curl.exe -sS -L --max-time 20 $url 2>&1 | Out-String } until ($page -match 'Laravel' -or (Get-Date) -gt $deadline)
            if ($page -notmatch 'Laravel') { throw "$url didn't serve the shop:`n$($page.Substring(0, [Math]::Min(300, $page.Length)))" }
        } else {
            Write-Host "::warning::Cloudflare hadn't published $url after 90 s: the page behind it was not checked"
        }
        $after = @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalAddress -notin '127.0.0.1', '::1' } | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" })
        $new = @($after | Where-Object { $before -notcontains $_ })
        if ($new.Length) { throw "listening beyond loopback since sharing: $($new -join ', ')" }
        $listed = ((& $Kiln --json service list | Select-Object -Last 1 | ConvertFrom-Json).data.instances | Where-Object { $_.kind -eq 'tunnel' })
        if ($listed.shared_url -ne $url) { throw "service list says $($listed.shared_url)" }
    } finally {
        & $Kiln share shop --stop 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
    if (@(Get-CimInstance Win32_Process -Filter "Name='kiln-cloudflared.exe'").Length) { throw 'cloudflared still runs after --stop' }
}
Check 'kiln share shop --lan (ADR 0076 §4): one listener on the private address, serving that site to any name, gone after --stop' {
    $beyond = { @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalAddress -notin '127.0.0.1', '::1', '0.0.0.0', '::' } | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) }
    $before = & $beyond
    try {
        $out = Kiln share shop --lan
        $url = [regex]::Match($out, 'http://(10|172|192)\.[0-9.]+:\d+').Value
        if (-not $url) { throw "no private address in:`n$out" }
        $page = curl.exe -sS --max-time 20 $url 2>&1 | Out-String
        if ($page -notmatch 'Laravel') { throw "$url didn't serve the shop:`n$($page.Substring(0, [Math]::Min(300, $page.Length)))" }
        $new = @(& $beyond | Where-Object { $before -notcontains $_ })
        if ($new.Length -ne 1 -or "http://$($new[0])" -ne $url) { throw "new listeners beyond loopback: $($new -join ', ')" }
        $site = ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites | Where-Object { $_.host -eq 'shop.test' })
        if ($site.lan_url -ne $url) { throw "sites says $($site.lan_url)" }
    } finally {
        & $Kiln share shop --lan --stop 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
    $left = @(& $beyond | Where-Object { $before -notcontains $_ })
    if ($left.Length) { throw "still listening after --stop: $($left -join ', ')" }
}
Check 'kiln git (ADR 0075): branches read, no switch over changes, a worktree served as its own site, then removed' {
    $repo = Join-Path $projects 'gitsite'
    Kiln new gitsite --template empty --path $projects | Out-Null
    try {
        $g = { param([string[]] $a) & git -C $repo @a 2>&1 | Out-String }
        & $g init, '-q', '-b', 'main' | Out-Null
        & $g config, 'user.email', 'ci@kiln.invalid' | Out-Null
        & $g config, 'user.name', 'Kiln CI' | Out-Null
        & $g add, '-A' | Out-Null
        & $g commit, '-q', '-m', 'first' | Out-Null
        & $g branch, 'feature/checkout' | Out-Null
        $data = (& $Kiln --json git branches gitsite | Select-Object -Last 1 | ConvertFrom-Json).data
        if ($data.current -ne 'main' -or $data.branches -notcontains 'feature/checkout' -or $data.dirty) { throw "branches: $($data | ConvertTo-Json -Compress)" }
        Add-Content (Join-Path $repo 'public\index.php') '<?php // a change'
        $refused = (& $Kiln git switch gitsite feature/checkout 2>&1 | Out-String)
        $global:LASTEXITCODE = 0
        Expect 'uncommitted changes' $refused
        & $g checkout, '--', '.' | Out-Null
        Expect 'gitsite.test is on feature/checkout now' (Kiln git switch gitsite feature/checkout)
        Kiln git switch gitsite main | Out-Null
        Kiln git worktree add gitsite feature/checkout | Out-Null
        Expect 'It works.' (Page (SiteBase 'feature-checkout.gitsite'))
        $tree = ((& $Kiln --json git branches gitsite | Select-Object -Last 1 | ConvertFrom-Json).data.worktrees | Select-Object -First 1)
        if ($tree.host -ne 'feature-checkout.gitsite.test') { throw "worktree: $($tree | ConvertTo-Json -Compress)" }
        Expect 'Removed the worktree' (Kiln git worktree remove gitsite feature/checkout)
        if (Test-Path "$repo-feature-checkout") { throw 'the worktree folder is still there' }
        if ((Kiln sites) -match 'feature-checkout') { throw 'the worktree is still served' }
    } finally {
        & $Kiln unlink gitsite 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        Remove-Item -Recurse -Force $repo, "$repo-feature-checkout" -ErrorAction SilentlyContinue
    }
}
Check 'worktrees ready to use (ADR 0098): two made at once with their own databases, on the main site''s PHP and HTTPS; a change in one reaches neither the other nor the main site; removal keeps a database unless told' {
    $trees = Join-Path $projects 'trees'
    robocopy $shop $trees /E /XJ /NFL /NDL /NJH /NJS /XD vendor node_modules /XF .env | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed ($LASTEXITCODE)" }
    $global:LASTEXITCODE = 0
    $running = @()
    try {
        Kiln init $trees --db mysql-8.4 --no-build --yes | Out-Null
        Kiln secure trees | Out-Null
        Kiln isolate '8.5' trees | Out-Null
        $g = { param([string[]] $a) & git -C $trees @a 2>&1 | Out-String }
        & $g init, '-q', '-b', 'main' | Out-Null
        & $g config, 'user.email', 'ci@kiln.invalid' | Out-Null
        & $g config, 'user.name', 'Kiln CI' | Out-Null
        & $g add, '-A' | Out-Null
        & $g commit, '-q', '-m', 'first' | Out-Null
        $user = { param($name) "INSERT INTO users (name, email, password) VALUES ('$name', '$name@kiln.invalid', 'x');" }
        $count = { param($db) [int] [regex]::Match((Client 'mysql-8.4' $db 'SELECT COUNT(*) FROM users;'), '(?m)^\s*(\d+)').Groups[1].Value }
        Client 'mysql-8.4' 'trees' (& $user 'main') | Out-Null

        # As two assistants would, at the same time.
        foreach ($pair in @('feature/a', 'empty'), @('feature/b', 'copy')) {
            $log = Join-Path $dir "worktree-$($pair[1]).log"
            $running += Start-Process $Kiln -ArgumentList 'git', 'worktree', 'add', 'trees', $pair[0], '--new', '--db', $pair[1] `
                -RedirectStandardOutput $log -RedirectStandardError "$log.err" -NoNewWindow -PassThru
        }
        # Composer runs in both: another change goes through meanwhile.
        $deadline = (Get-Date).AddSeconds(120)
        while (-not (Test-Path "$trees-feature-a\vendor") -and -not (Test-Path "$trees-feature-b\vendor") -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
        $before = @($running | Where-Object { -not $_.HasExited }).Count
        Kiln group trees CI | Out-Null
        $after = @($running | Where-Object { -not $_.HasExited }).Count
        if ($before -eq 2 -and $after -eq 0) { throw 'another change waited for both worktrees to be done' }
        foreach ($p in $running) { $p.WaitForExit() }
        $said = @('empty', 'copy') | ForEach-Object { (Get-Content (Join-Path $dir "worktree-$_.log"), (Join-Path $dir "worktree-$_.log.err") -Raw) -join "`n" }
        foreach ($text in $said) { Expect 'Ready: https://feature-' $text }

        # Each on its own database, by what the app itself says, with the main site's settings.
        $sites = (& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites
        foreach ($branch in 'a', 'b') {
            $site = $sites | Where-Object { $_.host -eq "feature-$branch.trees.test" }
            if (-not $site.secure -or $site.php.pinned -ne '8.5') { throw "feature-$branch.trees.test: $($site | ConvertTo-Json -Depth 4)" }
            Expect "trees_feature_$branch" (Kiln tinker "feature-$branch.trees" 'echo DB::connection()->getDatabaseName();')
            Expect "APP_URL=https://feature-$branch.trees.test" (Get-Content "$trees-feature-$branch\.env" -Raw)
            $uri = [Uri] $site.url
            $page = curl.exe -sS -L --max-time 60 --ssl-revoke-best-effort --cacert "$env:APPDATA\Kiln\ca\root.crt" --resolve "$($uri.Host):$($uri.Port):127.0.0.1" $site.url 2>&1 | Out-String
            if ($page -notmatch 'Laravel') { throw "$($site.url) answered:`n$($page.Substring(0, [Math]::Min(400, $page.Length)))" }
        }
        $counts = { "$(& $count 'trees') $(& $count 'trees_feature_a') $(& $count 'trees_feature_b')" }
        if ((& $counts) -ne '1 0 1') { throw "users in main, empty and copy: $(& $counts)" }
        # Changed through one app, then the other: only its own.
        Kiln tinker feature-a.trees 'DB::table(''users'')->insert([''name'' => ''a'', ''email'' => ''a@kiln.invalid'', ''password'' => ''x'']);' | Out-Null
        if ((& $counts) -ne '1 1 1') { throw "after a change in feature/a: $(& $counts)" }
        Kiln run feature-b.trees artisan migrate:fresh --force | Out-Null
        if ((& $counts) -ne '1 1 0') { throw "after migrate:fresh in feature/b: $(& $counts)" }

        Expect 'trees_feature_a on mysql-8.4 is kept' (Kiln git worktree remove trees feature/a)
        Expect 'a snapshot is kept' (Kiln git worktree remove trees feature/b --delete-database)
        foreach ($branch in 'a', 'b') { if (Test-Path "$trees-feature-$branch") { throw "the folder of feature/$branch is still there" } }
        $left = (& $Kiln --json db list mysql-8.4 | Select-Object -Last 1 | ConvertFrom-Json).data.databases.name | Where-Object { $_ -like 'trees*' }
        if (($left -join ' ') -ne 'trees trees_feature_a') { throw "databases left: $($left -join ', ')" }
        if ((& $count 'trees') -ne 1 -or (& $count 'trees_feature_a') -ne 1) { throw 'a removal changed another database' }

        # A second connection, to a database of the project's, and a migration that empties it.
        Client 'mysql-8.4' $null 'CREATE DATABASE trees_crm; CREATE TABLE trees_crm.leads (id INT); INSERT INTO trees_crm.leads VALUES (1), (2);' | Out-Null
        & $g checkout, '-q', '-b', 'crm' | Out-Null
        $config = Join-Path $trees 'config\database.php'
        $crm = '''connections'' => [ ''crm'' => [''driver'' => ''mysql'', ''host'' => ''127.0.0.1'', ''port'' => env(''DB_PORT''), ''database'' => ''trees_crm'', ''username'' => ''root'', ''password'' => ''''],'
        Set-Content $config -Encoding ascii -Value ((Get-Content $config -Raw).Replace('''connections'' => [', $crm))
        Set-Content (Join-Path $trees 'database\migrations\2030_01_01_000000_crm.php') -Encoding ascii -Value '<?php return new class extends Illuminate\Database\Migrations\Migration { public function up(): void { Illuminate\Support\Facades\Schema::connection(''crm'')->drop(''leads''); } };'
        & $g add, '-A' | Out-Null
        & $g commit, '-q', '-m', 'crm' | Out-Null
        & $g checkout, '-q', 'main' | Out-Null
        $shared = (& $Kiln git worktree add trees crm --db empty 2>&1 | Out-String)
        $global:LASTEXITCODE = 0
        if ($shared -notmatch 'also reaches trees_crm' -or $shared -notmatch 'nothing of it was kept') { throw "a second database said:`n$shared" }
        if ((Client 'mysql-8.4' 'trees_crm' 'SELECT COUNT(*) FROM leads;') -notmatch '(?m)^\s*2\s*$') { throw 'the second database was changed' }

        # PostgreSQL's way of copying, and SQLite, which would go with its folder.
        Kiln env use postgres-18 --project $trees --yes | Out-Null
        Client 'postgres-18' 'trees' 'CREATE TABLE marks (v TEXT); INSERT INTO marks VALUES (''kept'');' | Out-Null
        Kiln git worktree add trees feature/pg --new --db copy --no-install | Out-Null
        Expect 'kept' (Client 'postgres-18' 'trees_feature_pg' 'SELECT v FROM marks;')
        Kiln git worktree remove trees feature/pg --delete-database | Out-Null
        Expect 'kept' (Client 'postgres-18' 'trees' 'SELECT v FROM marks;')

        # A Composer that fails: nothing of the worktree is left.
        & $g checkout, '-q', '-b', 'broken' | Out-Null
        Set-Content (Join-Path $trees 'composer.json') -Encoding ascii -Value '{"require": {"kiln-ci/no-such-package": "1.0"}}'
        Remove-Item (Join-Path $trees 'composer.lock')
        & $g commit, '-qam', 'broken' | Out-Null
        & $g checkout, '-q', 'main' | Out-Null
        $failed = (& $Kiln git worktree add trees broken --db empty 2>&1 | Out-String)
        $global:LASTEXITCODE = 0
        if ($failed -notmatch 'nothing of it was kept') { throw "a failed add said:`n$failed" }
        if ((Test-Path "$trees-broken") -or (Kiln sites) -match 'broken\.trees') { throw 'a failed worktree was left behind' }
        if ((Client 'postgres-18' $null 'SELECT datname FROM pg_database;') -match 'trees_broken') { throw 'its database was left behind' }
        if ((& $g branch) -notmatch 'broken') { throw 'the branch that was there is gone' }
    } finally {
        foreach ($p in $running) { if (-not $p.HasExited) { $p.WaitForExit(120000) | Out-Null } }
        foreach ($name in 'trees', 'feature-a.trees', 'feature-b.trees', 'feature-pg.trees', 'broken.trees') { & $Kiln unlink $name 2>&1 | Out-Null }
        foreach ($db in 'trees', 'trees_feature_a', 'trees_crm') { & $Kiln --json --confirmed db drop mysql-8.4 $db 2>&1 | Out-Null }
        & $Kiln --json --confirmed db drop postgres-18 trees 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $trees, "$trees-feature-a", "$trees-feature-b", "$trees-feature-pg", "$trees-broken", "$trees-crm"
    }
}
Check 'kiln new blog --template wordpress --db mysql-8.4 (P4D-07): from wordpress.org, its database made, wp-config.php written, its installer served' {
    $refused = (& $Kiln new nodb --template wordpress --path $projects 2>&1 | Out-String)
    $global:LASTEXITCODE = 0
    Expect 'WordPress needs a database' $refused
    $blog = Join-Path $projects 'blog'
    try {
        $out = Kiln new blog --template wordpress --db mysql-8.4 --path $projects
        Expect 'Created the database blog on mysql-8.4' $out
        $config = Get-Content (Join-Path $blog 'wp-config.php') -Raw
        if ($config -notmatch "'DB_NAME', 'blog'" -or $config -match 'put your unique phrase here') { throw "wp-config.php:`n$($config.Substring(0, [Math]::Min(600, $config.Length)))" }
        if ((Client 'mysql-8.4' 'blog' 'SELECT 1;') -notmatch '1') { throw 'no database blog' }
        $page = Page (SiteBase 'blog')
        if ($page -notmatch 'WordPress') { throw "no WordPress installer:`n$($page.Substring(0, [Math]::Min(400, $page.Length)))" }
        # The pinned download is the one wordpress.org's own SHA-1 names.
        $zip = Get-ChildItem "$env:LOCALAPPDATA\Kiln" -Recurse -Filter 'wordpress-7.1.4.zip' -ErrorAction SilentlyContinue | Select-Object -First 1
        $published = (curl.exe -sSL --max-time 30 'https://downloads.wordpress.org/release/wordpress-7.1.4.zip.sha1' | Out-String).Trim()
        if ($zip -and (Get-FileHash $zip.FullName -Algorithm SHA1).Hash.ToLower() -ne $published) { throw "SHA-1 differs from wordpress.org's $published" }
        # kiln env use on a WordPress site (ADR 0082): wp-config.php's constants, in place, with
        # the database made; undo puts every byte back.
        $configFile = Join-Path $blog 'wp-config.php'
        $before = (Get-FileHash $configFile -Algorithm SHA256).Hash
        $out = Kiln env use mysql-8.4 --project $blog --database blog_two --yes
        Expect 'Created the database blog_two on mysql-8.4' $out
        $op = [regex]::Match($out, 'kiln undo (\d+)').Groups[1].Value
        if (-not $op) { throw "no undo number:`n$out" }
        $config = Get-Content $configFile -Raw
        if ($config -notmatch "define\( 'DB_NAME', 'blog_two' \);" -or $config -notmatch "define\( 'DB_HOST', '127\.0\.0\.1:\d+' \);") { throw "wp-config.php after env use:`n$($config.Substring(0, [Math]::Min(1600, $config.Length)))" }
        if ($config -notmatch 'AUTH_KEY') { throw 'the keys and salts went' }
        if ((Page (SiteBase 'blog')) -notmatch 'WordPress') { throw 'no WordPress on blog_two' }
        Expect 'wp-config.php: DB_NAME' (Kiln history)
        Expect 'already points at mysql-8.4' (Kiln env use mysql-8.4 --project $blog --database blog_two --yes)
        $refused = & $Kiln env use mysql-8.4 --project $blog --cache --yes 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect "Laravel's settings" $refused
        Kiln undo $op --yes | Out-Null
        if ((Get-FileHash $configFile -Algorithm SHA256).Hash -ne $before) { throw "undo didn't put wp-config.php back:`n$(Get-Content $configFile -Raw)" }
    } finally {
        & $Kiln unlink blog 2>&1 | Out-Null
        & $Kiln --json --confirmed db drop mysql-8.4 blog 2>&1 | Out-Null
        & $Kiln --json --confirmed db drop mysql-8.4 blog_two 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        Remove-Item -Recurse -Force $blog -ErrorAction SilentlyContinue
    }
}
Check 'kiln new hello --template empty (ADR 0070): a folder with a first page, served at once' {
    $out = Kiln new hello --template empty --path $projects
    Expect 'first page in public/index.php' $out
    Expect 'It works.' (Page (SiteBase 'hello'))
    $refused = (& $Kiln new other --template symfony --db mysql-8.4 --path $projects 2>&1 | Out-String)
    $global:LASTEXITCODE = 0
    Expect '--db is for Laravel and WordPress projects' $refused
    if (Test-Path (Join-Path $projects 'other')) { throw 'a refused new made a folder' }
    Kiln unlink hello | Out-Null
    Remove-Item -Recurse -Force (Join-Path $projects 'hello')
}
foreach ($database in 'mariadb-11.8', 'postgres-18') {
    Check "the app migrates and serves pages on $database" {
        Kiln env use $database --project $shop --yes | Out-Null
        Push-Location $shop
        try { $out = Php artisan migrate --force } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { throw "migrate failed:`n$out" }
        ShopPage
        $count = Client $database 'shop' 'SELECT COUNT(*) FROM sessions;'
        if ($count -notmatch '[1-9]') { throw "no session row in $database`:`n$count" }
    }
}
Check 'back on MySQL 8.4' {
    Kiln env use mysql-8.4 --project $shop --yes | Out-Null
    ShopPage
}
$script:beforeRedis = EnvHash
$script:redisOp = ''; $script:mailOp = ''
Check 'kiln env use redis-8.10 --cache --session --queue: old and new values shown, then journaled' {
    $out = Kiln env use redis-8.10 --project $shop --cache --session --queue --yes
    # Only keys that change are shown (P4H-04): the cache store does; REDIS_CLIENT may not.
    Expect 'CACHE_STORE' $out
    # phpredis when the site's PHP loads it (P4G-04), else predis and how to add it.
    $client = [regex]::Match((Get-Content $envFile -Raw), '(?m)^REDIS_CLIENT=(\w+)').Groups[1].Value
    if ($client -eq 'predis') { Expect 'composer require predis/predis' $out }
    elseif ($client -ne 'phpredis') { throw "REDIS_CLIENT is '$client'" }
    $script:redisOp = [regex]::Match($out, 'kiln undo (\d+)').Groups[1].Value
    if (-not $script:redisOp) { throw "no undo number in:`n$out" }
}
Check 'kiln env use mailpit-1' {
    $out = Kiln env use mailpit-1 --project $shop --yes
    $script:mailOp = [regex]::Match($out, 'kiln undo (\d+)').Groups[1].Value
    $text = Get-Content $envFile -Raw
    if ($text -notmatch "(?m)^MAIL_PORT=$($script:smtp)\r?$") { throw "MAIL_PORT isn't $($script:smtp)" }
    if ($text -notmatch '(?m)^CACHE_STORE=redis\r?$') { throw 'CACHE_STORE isn''t redis' }
}
Check 'composer require predis/predis' {
    Push-Location $shop
    try { Php "$env:LOCALAPPDATA\Kiln\bin\composer.phar" require predis/predis --no-interaction }
    finally { Pop-Location }
}
Check 'Laravel''s cache, locks, tags, sessions, queues and limiters on Kiln''s Redis (spike 03''s checks)' {
    New-Item -ItemType Directory -Force (Join-Path $shop 'app\Console\Commands') | Out-Null
    Copy-Item (Join-Path $PSScriptRoot '..\..\spikes\windows-cache\KilnSpike.php') (Join-Path $shop 'app\Console\Commands\KilnSpike.php')
    Push-Location $shop
    try { $out = Php artisan kiln:spike } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0 -or $out -notmatch 'PASSED') { throw "the checks failed:`n$out" }
}
Check 'a mail sent by Laravel lands in Kiln''s Mailpit' {
    Set-Content (Join-Path $shop 'kiln-mail.php') -Encoding ascii -Value @'
<?php
require __DIR__ . '/vendor/autoload.php';
$app = require __DIR__ . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
Illuminate\Support\Facades\Mail::raw('hello from shop', fn ($m) => $m->to('you@example.test')->subject('from shop'));
echo "sent\n";
'@
    Push-Location $shop
    try { Expect 'sent' (Php kiln-mail.php) } finally { Pop-Location }
    if ((MailTotal) -ne 2) { throw "Mailpit has $(MailTotal) message(s)" }
}
Check 'kiln undo puts the .env back byte for byte' {
    Kiln undo $script:mailOp --yes | Out-Null
    Kiln undo $script:redisOp --yes | Out-Null
    if ((EnvHash) -ne $script:beforeRedis) { throw 'the .env differs from before the wiring' }
}
Check 'kiln history lists the wiring that is still in effect' { Expect 'DB_CONNECTION' (Kiln history) }
}

if (Runs 'sites') {
Say '== Project services: kiln.toml [services] and herd.yml (ADR 0046)'
Check 'kiln import herd maps herd.yml''s services into kiln.toml' {
    Set-Content (Join-Path $shop 'herd.yml') -Encoding ascii -Value @'
services:
    mysql:
        version: 8.0.36
        port: '${DB_PORT}'
    redis:
        version: 7.0.0
    minio:
        version: '2024'
    mariadb:
        version: 12.3
'@
    $out = Kiln import herd $shop
    Expect 'services: mysql 8.0, redis 7.0, rustfs 2024, mariadb 12.3' $out
    Expect 'minio became rustfs' $out
    Expect '[services]' (Get-Content (Join-Path $shop 'kiln.toml') -Raw)
}
Check 'kiln services up in the project: reuses, adds, starts and wires what kiln.toml lists' {
    $out = Kiln services up --project $shop --yes
    Expect 'Kiln has no MySQL 8.0; using 8.4.13' $out
    Expect 'mysql: using mysql-8.4' $out
    Expect 'redis: using redis-8.10' $out
    Expect 'rustfs: using rustfs-1' $out
    Expect 'running as mariadb-12.3' $out
    Expect 'mariadb-12.3 is a second database' $out
    $text = Get-Content $envFile -Raw
    foreach ($line in 'DB_CONNECTION=mysql', "REDIS_PORT=$($script:redisPort)", "AWS_ENDPOINT=http://127.0.0.1:$($script:s3)") {
        if ($text -notmatch "(?m)^$([regex]::Escape($line))\r?$") { throw "$line isn't in the .env" }
    }
}
}

if (Runs 'sites') {
Say '== Laravel Reverb in the project (ADR 0047)'
Check 'composer require laravel/reverb -W' {
    Get-Reverb
}
$script:reverb = 0
Check 'kiln service add reverb --project shop: php artisan reverb:start, kept up by Kiln, on loopback' {
    $out = Add-Reverb
    Expect 'running as reverb-shop' $out
    $script:reverb = PortOf $out 'reverb'
    if (-not $script:reverb) { throw "no port in:`n$out" }
    OnlyLoopback 'php' 1
}
Check 'kiln env use reverb-shop: its project by default, BROADCAST_CONNECTION and REVERB_*' {
    Kiln env use reverb-shop --yes | Out-Null
    $text = Get-Content $envFile -Raw
    foreach ($line in 'BROADCAST_CONNECTION=reverb', "REVERB_PORT=$($script:reverb)", 'REVERB_HOST=127.0.0.1', 'REVERB_APP_KEY=kiln-key') {
        if ($text -notmatch "(?m)^$([regex]::Escape($line))\r?$") { throw "$line isn't in the .env" }
    }
}
# A browser's opening WebSocket request; the server keeps the connection, so curl times out.
function Handshake {
    $answer = curl.exe -s -i --max-time 3 -H 'Connection: Upgrade' -H 'Upgrade: websocket' `
        -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' `
        "http://127.0.0.1:$($script:reverb)/app/kiln-key" 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    $answer
}
Check 'a browser''s WebSocket handshake is accepted' { Expect '101 Switching Protocols' (Handshake) }
Check 'Laravel broadcasts an event through it (a signed request Reverb checks)' {
    Set-Content (Join-Path $shop 'kiln-broadcast.php') -Encoding ascii -Value @'
<?php
require __DIR__ . '/vendor/autoload.php';
$app = require __DIR__ . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
Illuminate\Support\Facades\Broadcast::connection('reverb')->broadcast(['kiln'], 'hello', ['from' => 'ci']);
echo "kiln-broadcast-sent\n";
'@
    Push-Location $shop
    try { Expect 'kiln-broadcast-sent' (Php kiln-broadcast.php) } finally { Pop-Location }
}
Check 'service restart reverb-shop: it comes back' {
    Kiln service restart reverb-shop | Out-Null
    Expect '101 Switching Protocols' (Handshake)
}
}

if (Runs 'sites') {
Say '== Dev processes (ADR 0060)'
function QueueProcesses { @(Get-CimInstance Win32_Process -Filter "Name='php.exe'" | Where-Object { $_.CommandLine -match 'queue:(listen|work)' }) }
Check 'kiln service add queue --project shop: php artisan queue:listen, kept up by Kiln' {
    # The worker listens on the connection the .env has when it starts.
    Kiln env use redis-8.10 --project $shop --queue --yes | Out-Null
    Expect 'running as queue-shop' (Kiln service add queue --project $shop)
    $deadline = (Get-Date).AddSeconds(10)
    while ((QueueProcesses).Count -lt 1 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
    if ((QueueProcesses).Count -lt 1) { throw "no queue:listen process:`n$(Kiln service logs queue-shop)" }
}
Check 'a job dispatched by Laravel runs on it (the queue is Kiln''s Redis)' {
    $done = Join-Path $shop 'storage\kiln-queued.txt'
    Remove-Item $done -ErrorAction SilentlyContinue
    Set-Content (Join-Path $shop 'kiln-dispatch.php') -Encoding ascii -Value @'
<?php
require __DIR__ . '/vendor/autoload.php';
$app = require __DIR__ . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
dispatch(function () { file_put_contents(storage_path('kiln-queued.txt'), 'ran'); });
echo 'kiln-dispatched on ' . config('queue.default') . "\n";
'@
    Push-Location $shop
    try { $sent = Php kiln-dispatch.php } finally { Pop-Location }
    Expect 'kiln-dispatched' $sent
    Expect 'kiln-dispatched on redis' $sent
    $deadline = (Get-Date).AddSeconds(60)
    while (-not (Test-Path $done) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    if (-not (Test-Path $done)) { throw "the job didn't run within 60 s:`n$(Kiln service logs queue-shop)" }
    # The worker logs DONE just after the job's own write: wait for the line too.
    $deadline = (Get-Date).AddSeconds(15)
    while ($true) {
        $workerLog = Kiln service logs queue-shop
        if ($workerLog -match 'DONE' -or (Get-Date) -gt $deadline) { break }
        Start-Sleep -Milliseconds 500
    }
    Expect 'DONE' $workerLog
    # The app finds it by the site's folder, exactly as `sites` gives it (ADR 0060 §6).
    $site = ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites | Where-Object { $_.host -eq 'shop.test' }).project
    $inst = ((& $Kiln --json service list | Select-Object -Last 1 | ConvertFrom-Json).data.instances | Where-Object { $_.name -eq 'queue-shop' }).project
    if ($site -ne $inst) { throw "site folder $site, instance folder $inst" }
}
Check 'a second queue worker for the same site (ADR 0069): its own process, removed on its own' {
    # Listeners only (a job runs in a queue:work child), counted as an array even when one.
    function Listeners { @(Get-CimInstance Win32_Process -Filter "Name='php.exe'" | Where-Object { $_.CommandLine -match 'queue:listen' }) }
    Expect 'running as queue-shop-2' (Kiln service add queue --project $shop --name queue-shop-2)
    $deadline = (Get-Date).AddSeconds(15)
    do { $now = @(Listeners); if ($now.Length -ge 2) { break }; Start-Sleep -Milliseconds 250 } while ((Get-Date) -lt $deadline)
    if ($now.Length -ne 2) { throw "$($now.Length) listener(s):`n$($now.CommandLine -join "`n")" }
    Kiln service remove queue-shop-2 | Out-Null
    $deadline = (Get-Date).AddSeconds(15)
    do { $now = @(Listeners); if ($now.Length -le 1) { break }; Start-Sleep -Milliseconds 250 } while ((Get-Date) -lt $deadline)
    if ($now.Length -ne 1) { throw "$($now.Length) listener(s) after removing the second:`n$($now.CommandLine -join "`n")`n$(Kiln service list)" }
}
Check 'service stop queue-shop: no queue process is left (its own process tree is ended)' {
    Kiln service stop queue-shop | Out-Null
    $left = QueueProcesses
    if ($left.Count) { throw "still running:`n$($left.CommandLine -join "`n")" }
}
Check 'kiln service add scheduler --project shop: php artisan schedule:work' {
    Expect 'running as scheduler-shop' (Kiln service add scheduler --project $shop)
    $deadline = (Get-Date).AddSeconds(30)
    do { Start-Sleep -Milliseconds 500; $log = Kiln service logs scheduler-shop } until ($log -match 'scheduled tasks' -or (Get-Date) -gt $deadline)
    Expect 'scheduled tasks' $log
    # A dev process keeps its log apart from the services (ADR 0092 §3).
    $own = "$env:LOCALAPPDATA\Kiln\processes\scheduler-shop\scheduler-shop.log"
    if (-not (Test-Path $own)) { throw "no log at $own" }
    if (Test-Path "$env:LOCALAPPDATA\Kiln\services\scheduler-shop") { throw 'it has a folder in services too' }
}
Check 'kiln service add vite without node_modules: refused, naming npm install' {
    $out = (& $Kiln service add vite --project $shop 2>&1 | Out-String)
    if ($LASTEXITCODE -eq 0 -or $out -notmatch 'npm install') { throw "expected a refusal naming npm install:`n$out" }
    $global:LASTEXITCODE = 0
}
Check 'dump capture: dump() in a request goes to Kiln''s dump server, not the page (ADR 0062)' {
    Expect 'running as dumps-shop' (Kiln service add dumps --project $shop)
    $wired = Kiln env use dumps-shop --yes
    $op = [regex]::Match($wired, 'kiln undo (\d+)').Groups[1].Value
    Expect 'VAR_DUMPER_FORMAT=server' (Get-Content $envFile -Raw)
    Add-Content (Join-Path $shop 'routes\web.php') -Encoding ascii -Value "`nRoute::get('/kiln-dump', function () { dump(['kiln' => 'dumped-by-ci']); return 'after-the-dump'; });"
    $page = Page "$(SiteBase 'shop')kiln-dump"
    Expect 'after-the-dump' $page
    if ($page -match 'dumped-by-ci') { throw "the dump stayed in the page:`n$page" }
    $deadline = (Get-Date).AddSeconds(15)
    do { Start-Sleep -Milliseconds 500; $log = Kiln service logs dumps-shop } until ($log -match 'dumped-by-ci' -or (Get-Date) -gt $deadline)
    Expect 'dumped-by-ci' $log
    if ($op) { Kiln undo $op --yes | Out-Null }
}
Check 'the dev processes are removed; the project stays' {
    foreach ($name in 'queue-shop', 'scheduler-shop', 'dumps-shop') { Kiln service remove $name | Out-Null }
    if (-not (Test-Path (Join-Path $shop 'artisan'))) { throw 'the project lost its artisan' }
}
}

if (Runs 'sites') {
Say '== PECL extensions (ADR 0067)'
Check 'every pinned PECL build matches its SHA-256 on downloads.php.net' {
    $pins = Get-Content (Join-Path $PSScriptRoot '..\..\crates\kiln-php\src\pecl.rs') -Raw
    $found = [regex]::Matches($pins, 'archive: "(php_redis-([0-9.]+)-[^"]+)",\s*sha256: "([0-9a-f]{64})"')
    if ($found.Count -lt 4) { throw "found $($found.Count) pins" }
    foreach ($pin in $found) {
        $file = Join-Path $dir $pin.Groups[1].Value
        curl.exe -fsSL --max-time 120 -o $file "https://downloads.php.net/~windows/pecl/releases/redis/$($pin.Groups[2].Value)/$($pin.Groups[1].Value)"
        if ($LASTEXITCODE -ne 0) { throw "couldn't download $($pin.Groups[1].Value)" }
        $sum = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
        if ($sum -ne $pin.Groups[3].Value) { throw "$($pin.Groups[1].Value): $sum, pinned $($pin.Groups[3].Value)" }
    }
}
Check 'kiln php ext add redis: checked, placed, turned on; phpredis talks to Kiln''s Redis' {
    # PHP 8.5 came with it (ADR 0072): adding it again finds it there, already on.
    $added = Kiln php ext add redis
    if ($added -notmatch 'redis is (now|already) on') { throw "ext add redis said:`n$added" }
    $port = ((& $Kiln --json service list | Select-Object -Last 1 | ConvertFrom-Json).data.instances | Where-Object { $_.name -eq 'redis-8.10' }).main_port
    $script = Join-Path $dir 'phpredis.php'
    Set-Content $script -Encoding ascii -Value "<?php `$r = new Redis(); `$r->connect('127.0.0.1', $port); `$r->set('kiln-phpredis', 'ok'); echo `$r->get('kiln-phpredis');"
    Expect 'ok' (Php $script)
    Expect 'redis' ((Php -m) -join "`n")
}
}

if (Runs 'sites') {
Say '== Stripe webhooks (ADR 0073)'
Check 'the Stripe CLI pin is the SHA-256 in Stripe''s own checksums file' {
    $sums = curl.exe -sSL --max-time 60 'https://github.com/stripe/stripe-cli/releases/download/v1.55.11/stripe-windows-checksums.txt' 2>&1 | Out-String
    Expect 'b869b8bb84d1ad4f7435a246ff83cca36337f9eb209264c9057675a99de6d31e  stripe_1.55.11_windows_x86_64.zip' $sums
}
Check 'service add stripe --project shop: refused without a key, then stripe listen with the key kept off its command line and log' {
    $refused = (& $Kiln service add stripe --project $shop 2>&1 | Out-String)
    $global:LASTEXITCODE = 0
    Expect 'STRIPE_SECRET' $refused
    $saved = [IO.File]::ReadAllText($envFile)
    $fake = 'sk_test_kilnci0000notarealkey'
    try {
        [IO.File]::WriteAllText($envFile, $saved.TrimEnd() + "`nSTRIPE_SECRET=$fake`n")
        Expect 'running as stripe-shop' (Kiln service add stripe --project $shop)
        # A fake key makes it exit, and Kiln starts it again: catch one run's command line.
        $line = ''
        $deadline = (Get-Date).AddSeconds(45)
        do {
            Start-Sleep -Milliseconds 300
            $line = (@(Get-CimInstance Win32_Process -Filter "Name='kiln-stripe.exe'") | Where-Object { $_.CommandLine } | Select-Object -First 1).CommandLine
        } until ($line -or (Get-Date) -gt $deadline)
        if (-not $line) { throw "never saw kiln-stripe.exe's command line:`n$(Kiln service logs stripe-shop)" }
        if ($line -match [regex]::Escape($fake)) { throw "the key is on its command line: $line" }
        Expect '/stripe/webhook' $line
        # It gets as far as Stripe refusing the key: arguments the CLI rejects end it before
        # that, every time (I-108), and this check used to pass if it glimpsed one such run.
        Start-Sleep -Seconds 3
        $said = Kiln service logs stripe-shop
        if ($said -match 'must specify|unknown flag|no longer supported') { throw "the Stripe CLI rejects its arguments:`n$said" }
        if ((Kiln service logs stripe-shop) -match [regex]::Escape($fake)) { throw 'the key is in its log' }
    } finally {
        # Always: a listener left crash-looping on a fake key would fail the service counts later.
        & $Kiln service remove stripe-shop 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        [IO.File]::WriteAllText($envFile, $saved)
    }
}
}

if (Runs 'sites') {
Say '== Xdebug on demand (ADR 0061)'
Check 'every pinned Xdebug build matches its SHA-256 on xdebug.org' {
    $pins = Get-Content (Join-Path $PSScriptRoot '..\..\crates\kiln-php\src\xdebug.rs') -Raw
    $found = [regex]::Matches($pins, 'file: "(php_xdebug-[^"]+)",\s*sha256: "([0-9a-f]{64})"')
    if ($found.Count -lt 4) { throw "found $($found.Count) pins" }
    foreach ($pin in $found) {
        $file = Join-Path $dir $pin.Groups[1].Value
        # curl: Windows PowerShell's web client rejects xdebug.org's response line.
        curl.exe -fsSL --max-time 120 -o $file "https://xdebug.org/files/$($pin.Groups[1].Value)"
        if ($LASTEXITCODE -ne 0) { throw "couldn't download $($pin.Groups[1].Value)" }
        $sum = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
        if ($sum -ne $pin.Groups[2].Value) { throw "$($pin.Groups[1].Value): $sum, pinned $($pin.Groups[2].Value)" }
    }
}
Set-Content (Join-Path $shop 'public\kiln-xdebug.php') -Encoding ascii -Value "<?php echo extension_loaded('xdebug') ? 'debug' : 'plain';"
$xdebugUrl = "$(SiteBase 'shop')kiln-xdebug.php"
function XdebugPage([string[]] $more = @()) {
    $uri = [Uri] $xdebugUrl
    (curl.exe -sS --max-time 30 --resolve "$($uri.Host):$($uri.Port):127.0.0.1" @more $xdebugUrl 2>&1 | Out-String).Trim()
}
Check 'kiln record and kiln queries (ADR 0105): a loop found by its line on a real Laravel app, no value kept, other workers untouched' {
    Add-Content (Join-Path $shop 'routes\web.php') -Encoding ascii -Value @'

Route::get('/kiln-loop', function () {
    foreach (range(1, 7) as $n) {
        Illuminate\Support\Facades\DB::table('users')->where('email', "secret-$n@example.com")->count();
    }
    return 'looped ' . (get_cfg_var('kiln.record') ? 'recorded' : 'plain');
});
'@
    $url = "$(SiteBase 'shop')kiln-loop"
    Expect 'looped plain' (Page $url)
    Expect 'Nothing is recorded' (Kiln queries shop)
    Expect 'is being recorded' (Kiln record on shop)
    Expect 'looped recorded' (Page "$($url)?api_token=secret-9")
    $data = (& $Kiln --json queries shop | Select-Object -Last 1 | ConvertFrom-Json).data
    $request = $data.requests | Where-Object { $_.uri -like '/kiln-loop[?]api_token=*' } | Select-Object -First 1
    if (-not $data.recording -or -not $request -or $request.repeated -ne 7) { throw "queries: $($data | ConvertTo-Json -Depth 5)" }
    $detail = Kiln queries shop $request.id
    Expect 'ran 7 times' $detail
    Expect 'routes/web.php:' $detail
    $kept = Get-ChildItem "$env:LOCALAPPDATA\Kiln\record\requests" -File | Get-Content -Raw | Out-String
    if ($kept -match 'secret-') { throw 'a value given to a query or an address was kept' }
    Expect 'isn''t recorded any more' (Kiln record off shop)
    Expect 'looped plain' (Page $url)
    Expect 'is deleted' (Kiln record clear shop)
    if (Get-ChildItem "$env:LOCALAPPDATA\Kiln\record\requests" -File) { throw 'something recorded is left' }
}
Check 'OPcache (I-157, I-158): on in PHP 8.4 as in 8.5, an edit shows on the next request, and another copy of the same PHP doesn''t keep Kiln''s from starting' {
    $site = Join-Path $dir 'opc'
    New-Item -ItemType Directory $site | Out-Null
    $page = Join-Path $site 'index.php'
    # Saved a while ago: PHP doesn't keep a file younger than two seconds.
    function Save([string] $text, [int] $minutesAgo) {
        Set-Content $page -Encoding ascii -Value "<?php `$s = function_exists('opcache_get_status') ? opcache_get_status() : false; echo '$text ', PHP_MINOR_VERSION, ' ', isset(`$s['scripts'][__FILE__]) ? 'kept' : 'not kept', ' ', ini_get('opcache.cache_id');"
        (Get-Item $page).LastWriteTime = (Get-Date).AddMinutes(-$minutesAgo)
    }
    Save 'one' 9
    Push-Location $site
    try { Expect 'opc.test' (Kiln link opc) } finally { Pop-Location }
    $newest = ((& $Kiln --json php list | Select-Object -Last 1 | ConvertFrom-Json).data).serves
    Expect "PHP 8.4" (Kiln php install 8.4)
    foreach ($php in '8.4', '8.5') {
        Expect "PHP $php" (Kiln isolate $php opc)
        $minor = $php.Split('.')[1]
        Save "first-$minor" 9
        # Each worker compiles it once; the page says from its second request on that it is kept.
        $said = ''
        foreach ($n in 1..20) { $said = Page (SiteBase 'opc'); if ($said -match "^first-$minor $minor kept kiln[0-9a-f]{16}") { break } }
        Expect "first-$minor $minor kept kiln" $said
        Save "second-$minor" 5
        foreach ($n in 1..8) { Expect "second-$minor" (Page (SiteBase 'opc')) }
    }
    # Another copy of this PHP with OPcache on, started first: what Herd's PHP is to Kiln's.
    $from = Join-Path $env:LOCALAPPDATA "Kiln\php\$newest"
    $copy = Join-Path $dir 'php-copy'
    Copy-Item $from $copy -Recurse
    Kiln web stop | Out-Null
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $listener.Start(); $port = $listener.LocalEndpoint.Port; $listener.Stop()
    $other = Start-Process (Join-Path $copy 'php-cgi.exe') -ArgumentList '-n', '-d', 'opcache.enable=1', '-b', "127.0.0.1:$port" -PassThru -WindowStyle Hidden
    try {
        Start-Sleep 2
        if ($other.HasExited) { throw "the other PHP didn't start: exit code $($other.ExitCode)" }
        Kiln web start | Out-Null
        Expect 'second-5' (Page (SiteBase 'opc'))
    } finally {
        if (-not $other.HasExited) { Stop-Process -Id $other.Id -Force }
        Push-Location $site
        try { Kiln unlink opc | Out-Null } finally { Pop-Location }
    }
    $older = (& $Kiln --json php list | Select-Object -Last 1 | ConvertFrom-Json).data.versions.version | Where-Object { $_ -like '8.4.*' }
    Kiln php remove $older | Out-Null
    Remove-Item $copy, $site -Recurse -Force
}
Check 'kiln php xdebug on: fetched, checked, loaded by a debug worker of its own' {
    Expect 'is on for PHP' (Kiln php xdebug on)
    $list = (Kiln --json php list) -split "`n" | Where-Object { $_ } | Select-Object -Last 1 | ConvertFrom-Json
    if (-not ($list.data.versions | Where-Object { $_.xdebug })) { throw "no version has xdebug on: $($list | ConvertTo-Json -Depth 4)" }
}
Check 'a request without a trigger stays on the plain workers' {
    $page = XdebugPage
    if ($page -ne 'plain') { throw "got: $page" }
}
Check 'the XDEBUG_SESSION cookie and ?XDEBUG_SESSION_START reach the debug worker' {
    $cookie = XdebugPage @('-H', 'Cookie: other=1; XDEBUG_SESSION=kiln')
    if ($cookie -notmatch 'debug\s*$') { throw "with the cookie: $cookie" }
    $uri = [Uri] $xdebugUrl
    $query = (curl.exe -sS --max-time 30 --resolve "$($uri.Host):$($uri.Port):127.0.0.1" "$($xdebugUrl)?XDEBUG_SESSION_START=1" 2>&1 | Out-String).Trim()
    if ($query -notmatch 'debug\s*$') { throw "with the query: $query" }
    # A cookie whose value only mentions the name isn't a trigger.
    $other = XdebugPage @('-H', 'Cookie: note=XDEBUG_SESSION=kiln')
    if ($other -ne 'plain') { throw "with another cookie: $other" }
}
Check 'Xdebug connects to an editor listening on 127.0.0.1:9003 (its init packet arrives)' {
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 9003)
    $listener.Start()
    try {
        $out = Join-Path $dir 'xdebug-page.txt'
        $uri = [Uri] $xdebugUrl
        $curl = Start-Process curl.exe -NoNewWindow -PassThru -RedirectStandardOutput $out `
            -ArgumentList @('-sS', '--max-time', '30', '--resolve', "$($uri.Host):$($uri.Port):127.0.0.1", '-H', '"Cookie: XDEBUG_SESSION=kiln"', $xdebugUrl)
        $accept = $listener.AcceptTcpClientAsync()
        if (-not $accept.Wait(20000)) { throw 'Xdebug never connected' }
        $client = $accept.Result
        $client.ReceiveTimeout = 10000
        $buffer = New-Object byte[] 4096
        $read = $client.GetStream().Read($buffer, 0, $buffer.Length)
        $init = [System.Text.Encoding]::UTF8.GetString($buffer, 0, $read)
        $client.Close()   # the editor goes away: the request carries on
        if ($init -notmatch '<init ') { throw "not an init packet: $init" }
        if (-not $curl.WaitForExit(30000)) { throw 'the request never finished' }
        if ((Get-Content $out -Raw).Trim() -ne 'debug') { throw "the page said: $(Get-Content $out -Raw)" }
    } finally { $listener.Stop() }
}
Check 'Xdebug modes (ADR 0088): profile on a trigger writes a cachegrind file, clear deletes it; a test run with --coverage gets Xdebug by itself' {
    Expect 'runs debug, profile now' (Kiln php xdebug mode 'debug,profile')
    try {
        Kiln php xdebug clear | Out-Null
        # XDEBUG_SESSION starts only step debugging; XDEBUG_TRIGGER starts every mode on.
        if ((XdebugPage @('-H', 'Cookie: XDEBUG_TRIGGER=1')) -notmatch 'debug\s*$') { throw 'the triggered request missed the debug worker' }
        $deadline = (Get-Date).AddSeconds(15)
        do {
            $status = (& $Kiln --json php xdebug status | Select-Object -Last 1 | ConvertFrom-Json).data
            if (-not ($status.files | Where-Object { $_.name -like 'cachegrind.out.*' })) { Start-Sleep -Milliseconds 500 }
        } while (-not ($status.files | Where-Object { $_.name -like 'cachegrind.out.*' }) -and (Get-Date) -lt $deadline)
        if (-not ($status.files | Where-Object { $_.name -like 'cachegrind.out.*' })) { throw "no profile written: $($status | ConvertTo-Json -Depth 4)" }
        if (($status.modes -join ',') -ne 'debug,profile') { throw "modes: $($status.modes -join ',')" }
        Expect 'Deleted' (Kiln php xdebug clear)
        if (((& $Kiln --json php xdebug status | Select-Object -Last 1 | ConvertFrom-Json).data.files).Count -ne 0) { throw 'clear left files' }
        $refused = & $Kiln php xdebug mode coverage 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect 'coverage is for test runs' $refused
        # Coverage: PHPUnit's report needs a driver; Kiln loads Xdebug for this run only.
        $coverage = & $Kiln run shop phpunit --coverage-text --colors=never 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        if ($coverage -match 'No code coverage driver' -or $coverage -notmatch 'Code Coverage Report') { throw "phpunit --coverage-text:`n$coverage" }
    } finally {
        & $Kiln php xdebug mode debug 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
}
Check 'kiln php xdebug off: the debug worker is gone, the cookie gets the plain workers' {
    Expect 'is off for PHP' (Kiln php xdebug off)
    $page = XdebugPage @('-H', 'Cookie: XDEBUG_SESSION=kiln')
    if ($page -ne 'plain') { throw "with the cookie after off: $page" }
    # The retired worker stops in the background, after Caddy has moved off it.
    $deadline = (Get-Date).AddSeconds(10)
    do {
        $debug = @(Get-CimInstance Win32_Process -Filter "Name='php-cgi.exe'" | Where-Object { $_.CommandLine -match 'xdebug' })
        if ($debug.Count) { Start-Sleep -Milliseconds 250 }
    } while ($debug.Count -and (Get-Date) -lt $deadline)
    if ($debug.Count) { throw "a debug worker is left:`n$($debug.CommandLine -join "`n")" }
}
}

if (Runs 'daemon') {
Say '== Sites that serve themselves (ADR 0102)'

# Shows it, starts it, and checks it is served at its name, comes back when killed, and stops whole.
function AppChecks($site, $folder, $command, $says) {
    $out = Kiln link $site --path $folder --secure
    Expect $command $out
    Expect "kiln app start $site" $out
    $url = [regex]::Match((Kiln sites), "https://$site\.test[^\s]*").Value
    if (-not $url) { throw "no HTTPS URL in:`n$(Kiln sites)" }
    # Nothing ran because the folder was linked, and its files aren't served.
    Expect "$site.test isn't running" (SecurePage $url)
    $source = SecurePage "$($url.TrimEnd('/'))/secret.txt"
    if ($source -match 'not for visitors') { throw 'the project''s files are served' }
    # Shown first: without a yes it stops at its question.
    $shown = & $Kiln --json app start $site 2>&1 | Out-String
    if ($LASTEXITCODE -ne 3) { throw "exit code $LASTEXITCODE without a yes:`n$shown" }
    $global:LASTEXITCODE = 0
    Expect '"type":"preview"' $shown
    if ((AppOf "$site.test").state -ne 'stopped') { throw 'it started without a yes' }

    Expect "$site.test runs" (Kiln app start $site --yes)
    $app = AppOf "$site.test"
    if ($app.state -ne 'running') { throw "its state is $($app.state)" }
    Expect $says (SecurePage $url)
    $wide = Get-NetTCPConnection -State Listen -LocalPort $app.port | Where-Object { $_.LocalAddress -notin '127.0.0.1', '::1' }
    if ($wide) { throw "it listens on $($wide.LocalAddress)" }
    $doctor = Kiln doctor $site
    Expect '0 problem(s)' $doctor

    # Killed, it is back with another process, at the same address.
    $first = ListenerOn $app.port
    Stop-Process -Id $first -Force
    $deadline = (Get-Date).AddSeconds(60)
    do { Start-Sleep -Milliseconds 500; $now = ListenerOn $app.port } until (($now -and $now -ne $first) -or (Get-Date) -gt $deadline)
    if (-not $now -or $now -eq $first) { throw "it didn't come back:`n$(Kiln app logs $site)" }
    Expect $says (SecurePage $url)
    # What it printed at both starts.
    $lines = @((Kiln app logs $site) -split "`n" | Where-Object { $_ -match 'up on' })
    if ($lines.Count -lt 2) { throw "its log has $($lines.Count) start(s):`n$(Kiln app logs $site)" }

    Kiln app stop $site | Out-Null
    if (ListenerOn $app.port) { throw 'something still listens on its port after the stop' }
    Expect "$site.test isn't running" (SecurePage $url)
    # Agreed to: it starts again without a question. Its site goes, and it goes with it.
    Kiln service start "app-$site" | Out-Null
    $deadline = (Get-Date).AddSeconds(60)
    while ((AppOf "$site.test").state -ne 'running' -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    Expect $says (SecurePage $url)
    Expect "Stopped its app (app-$site) too" (Kiln unlink $site)
    if (ListenerOn $app.port) { throw 'its app outlived its site' }
    if ((Kiln service list) -match "app-$site") { throw 'its instance outlived its site' }
}
$apps = Join-Path $dir 'apps'
if (Get-Command go -ErrorAction SilentlyContinue) {
    Check 'a Go project: its command shown, then served at https://stock.test, back after a kill, its log read, gone with its site' {
        $folder = Join-Path $apps 'stock'
        New-Item -ItemType Directory -Force $folder | Out-Null
        PlainFile (Join-Path $folder 'secret.txt') 'not for visitors'
        PlainFile (Join-Path $folder 'go.mod') "module stock`n`ngo 1.21`n"
        PlainFile (Join-Path $folder 'main.go') @'
package main

import (
	"fmt"
	"net/http"
	"os"
)

func main() {
	http.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) { fmt.Fprint(w, "stock, from Go") })
	fmt.Println("up on", os.Getenv("PORT"))
	panic(http.ListenAndServe("127.0.0.1:"+os.Getenv("PORT"), nil))
}
'@
        AppChecks 'stock' $folder 'go run .' 'stock, from Go'
    }
} else { Say 'SKIP a Go project: this runner has no Go' }
if (Get-Command python -ErrorAction SilentlyContinue) {
    Check 'a Python project: recognised by its manage.py, run by its own .venv, served at https://ledger.test, back after a kill' {
        $folder = Join-Path $apps 'ledger'
        New-Item -ItemType Directory -Force $folder | Out-Null
        PlainFile (Join-Path $folder 'secret.txt') 'not for visitors'
        # What Django's runserver does with its address, without installing Django.
        PlainFile (Join-Path $folder 'manage.py') @'
# Stands in for django.core.management.
import http.server
import sys


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ledger, from Python")


command, address = sys.argv[1:]
assert command == "runserver"
host, port = address.split(":")
print("up on", port)
http.server.ThreadingHTTPServer((host, int(port)), Page).serve_forever()
'@
        python -m venv --without-pip (Join-Path $folder '.venv')
        AppChecks 'ledger' $folder '.venv/Scripts/python.exe manage.py runserver' 'ledger, from Python'
    }
    Check 'a real FastAPI project, as its tutorial leaves it: known by its code, and each edit shows at https://menu.test' {
        $folder = Join-Path $apps 'menu'
        New-Item -ItemType Directory -Force $folder | Out-Null
        $code = "from fastapi import FastAPI`n`napp = FastAPI()`n`n`n@app.get('/')`nasync def root():`n    return {'message': 'EDIT'}`n"
        PlainFile (Join-Path $folder 'main.py') $code.Replace('EDIT', 'as written')
        python -m venv (Join-Path $folder '.venv')
        & (Join-Path $folder '.venv\Scripts\python.exe') -m pip install --quiet --disable-pip-version-check 'fastapi==0.168.5' 'uvicorn==0.58.0'
        if ($LASTEXITCODE) { throw 'pip could not install FastAPI' }
        Expect '-m uvicorn main:app' (Kiln link menu --path $folder --secure)
        Expect 'menu.test runs' (Kiln app start menu --yes)
        $url = [regex]::Match((Kiln sites), 'https://menu\.test[^\s]*').Value
        Expect 'as written' (SecurePage $url)
        # Twice: uvicorn's second worker used to wait for a Ctrl+C that never reached it (I-171).
        foreach ($edit in 'edited once', 'edited twice') {
            PlainFile (Join-Path $folder 'main.py') $code.Replace('EDIT', $edit)
            $deadline = (Get-Date).AddSeconds(30)
            do { Start-Sleep -Milliseconds 500; $page = SecurePage $url } until ($page -match $edit -or (Get-Date) -gt $deadline)
            if ($page -notmatch $edit) { throw "'$edit' doesn't show:`n$page`n$(Kiln app logs menu)" }
        }
        Kiln unlink menu | Out-Null
    }
} else { Say 'SKIP a Python project: this runner has no Python' }

if (Get-Command node -ErrorAction SilentlyContinue) {
    Check 'a repository with two apps: linked in one go, each served at its own name, and nothing of the root' {
        $folder = Join-Path $apps 'market'
        $server = "require('http').createServer((q, a) => a.end('NAME, from the repository')).listen(process.env.PORT, '127.0.0.1')"
        foreach ($name in 'web', 'admin') {
            New-Item -ItemType Directory -Force (Join-Path $folder "apps\$name") | Out-Null
            PlainFile (Join-Path $folder "apps\$name\package.json") '{"scripts": {"start": "node server.js"}}'
            PlainFile (Join-Path $folder "apps\$name\server.js") $server.Replace('NAME', $name)
        }
        PlainFile (Join-Path $folder 'package.json') '{"workspaces": ["apps/*"]}'
        $alone = & $Kiln link --path $folder 2>&1 | Out-String
        if ($LASTEXITCODE -eq 0) { throw "the root was linked as files:`n$alone" }
        $global:LASTEXITCODE = 0
        # PowerShell breaks an error's line at the window's width.
        Expect 'kiln link --apps' ($alone -replace '\s+', ' ')
        Expect 'web.market.test' (Kiln link --apps --path $folder --secure --yes)
        foreach ($name in 'web', 'admin') {
            Expect "$name.market.test runs" (Kiln app start "$name.market" --yes)
            $url = [regex]::Match((Kiln sites), "https://$name\.market\.test[^\s]*").Value
            Expect "$name, from the repository" (SecurePage $url)
        }
        foreach ($name in 'web', 'admin') { Expect 'Stopped its app' (Kiln unlink "$name.market") }
    }
} else { Say 'SKIP a repository with two apps: this runner has no Node' }
}

if (Runs 'daemon') {
Say '== kilnd and services (ADR 0048)'
Check 'services keep running through kiln web stop' {
    Kiln web stop | Out-Null
    if ((MailTotal) -ne 2) { throw "Mailpit isn't answering with the web server stopped" }
    Kiln web start | Out-Null
}
Check 'daemon start; services.status lists the instances through the API' {
    Kiln daemon start | Out-Null
    $out = Kiln daemon call services.status
    foreach ($name in 'mailpit-1', 'mysql-8.4', 'reverb-shop') { Expect "`"$name`"" $out }
    Expect '"running"' $out
}
Check 'service.restart through the API (the CLI does it, under its lock)' {
    Expect '"ok": true' (Kiln daemon call service.restart '{\"name\":\"mailpit-1\"}')
    if ((MailTotal) -ne 2) { throw "Mailpit has $(MailTotal) message(s) after the restart" }
    $refused = (& $Kiln daemon call service.stop '{\"name\":\"--everything\"}' 2>&1 | Out-String)
    if ($refused -notmatch 'no service called') { throw "an unknown name went through:`n$refused" }
    $global:LASTEXITCODE = 0
}

Check 'kiln --json service list: shop.test uses mysql-8.4, read from its .env (ADR 0056)' {
    $last = (JsonLines @(& $Kiln --json service list))[-1]
    $mysql = $last.data.instances | Where-Object { $_.name -eq 'mysql-8.4' }
    if (-not ($mysql.used_by -contains 'shop.test')) { throw "mysql-8.4 used by: $($mysql.used_by -join ', ')" }
    if (-not $mysql.databases) { throw 'mysql-8.4 should hold databases' }
    $mailpit = $last.data.instances | Where-Object { $_.name -eq 'mailpit-1' }
    if ($mailpit.web -ne 'mailpit.test') { throw "mailpit-1's page: $($mailpit.web)" }
}
Check 'kiln env show: the project''s .env, secrets hidden, Kiln''s keys marked in --json' {
    $text = Kiln env show --project $shop
    Expect 'DB_PORT=' $text
    if ($text -match 'APP_KEY=base64') { throw "APP_KEY not hidden:`n$text" }
    $keys = (JsonLines @(& $Kiln --json env show --project $shop))[-1].data.keys
    $port = $keys | Where-Object { $_.key -eq 'DB_PORT' }
    if (-not $port.kiln) { throw "DB_PORT isn't marked as Kiln's: $($port | ConvertTo-Json)" }
    # The daemon reads only the folder of one of Kiln's sites, exactly as `sites` gives it.
    $project = ((JsonLines @(& $Kiln --json sites))[-1].data.sites | Where-Object { $_.host -eq 'shop.test' }).project
    $param = (ConvertTo-Json @{ project = $project } -Compress).Replace('"', '\"')
    Expect '"DB_DATABASE"' (Kiln daemon call env.show $param)
    $refused = (& $Kiln daemon call env.show '{\"project\":\"C:\\\\Windows\"}' 2>&1 | Out-String)
    if ($refused -notmatch "isn't the folder of one of Kiln's sites") { throw "a folder outside Kiln's sites was read:`n$refused" }
    $global:LASTEXITCODE = 0
}
Check 'kiln setup: what onboarding asks about, as it is on this runner (ADR 0057)' {
    $setup = (JsonLines @(& $Kiln --json setup))[-1].data
    if (-not $setup.ready) { throw "not ready: $($setup | ConvertTo-Json -Depth 4)" }
    if (-not ($setup.web.installed -and $setup.web.running)) { throw "web: $($setup.web | ConvertTo-Json)" }
    if (-not ($setup.php.versions -match '^8\.')) { throw "php: $($setup.php | ConvertTo-Json)" }
    if (-not $setup.ca.exists) { throw 'the CA was made earlier in this run' }
    if ($setup.hosts.sites -lt 1) { throw "sites: $($setup.hosts | ConvertTo-Json)" }
    Expect '"ready": true' (Kiln daemon call setup.status)
}
Check 'kiln settings: the TLD, the ports and who picked them, PHP workers (ADR 0058)' {
    $settings = (JsonLines @(& $Kiln --json settings))[-1].data
    if ($settings.tld -ne 'test') { throw "tld: $($settings.tld)" }
    if (-not ($settings.http.port -gt 0 -and $settings.https.port -gt 0)) { throw "ports: $($settings | ConvertTo-Json -Depth 3)" }
    if ($settings.php_workers -lt 1) { throw "workers: $($settings.php_workers)" }
    Expect '"php_workers"' (Kiln daemon call settings.get)
}
Check 'kiln logs: every log Kiln knows of, and following one through the daemon (ADR 0059)' {
    $sources = (JsonLines @(& $Kiln --json logs))[-1].data.sources
    foreach ($id in 'kiln', 'web', 'php') {
        if (-not ($sources | Where-Object { $_.id -eq $id })) { throw "no $id log in: $($sources.id -join ', ')" }
    }
    if (-not ($sources | Where-Object { $_.id -like 'service:*' })) { throw "no service logs in: $($sources.id -join ', ')" }
    $web = (JsonLines @(& $Kiln --json logs web --lines 5))[-1].data
    if ($web.lines.Count -lt 1) { throw "the web server's log is empty: $($web.path)" }
    $tail = (Kiln daemon call logs.tail '{\"source\":\"kiln\",\"lines\":5}') | ConvertFrom-Json
    if ($tail.offset -lt 1) { throw "logs.tail of the daemon's own log: $($tail | ConvertTo-Json)" }
    $since = (Kiln daemon call logs.tail ('{\"source\":\"kiln\",\"after\":' + $tail.offset + '}')) | ConvertFrom-Json
    if ($since.reset) { throw "a follow read started again: $($since | ConvertTo-Json)" }
    $refused = (& $Kiln daemon call logs.tail '{\"source\":\"C:\\\\Windows\\\\win.ini\"}' 2>&1 | Out-String)
    if ($refused -notmatch 'no log called') { throw "a file that isn't a log was read:`n$refused" }
    $global:LASTEXITCODE = 0
}
Check 'kiln footprint: Kiln''s processes with their memory, and its folders on disk' {
    $data = ((Kiln --json footprint) -split "`n" | Where-Object { $_ } | Select-Object -Last 1 | ConvertFrom-Json).data
    foreach ($label in 'Web server', 'PHP') {
        if (-not ($data.processes | Where-Object { $_.label -like "$label*" -and $_.memory_bytes -gt 0 })) { throw "no $label process in: $($data.processes.label -join ', ')" }
    }
    if (-not ($data.processes | Where-Object { $_.label -like 'mysql *' })) { throw "no MySQL in: $($data.processes.label -join ', ')" }
    # Their own memory is part of all they have in memory (a runner's Windows tells it).
    foreach ($p in $data.processes) { if ($p.private_bytes -le 0 -or $p.private_bytes -gt $p.memory_bytes) { throw "$($p.label): $($p.private_bytes) own of $($p.memory_bytes)" } }
    if (-not ($data.folders | Where-Object { $_.label -eq 'PHP' -and $_.bytes -gt 10MB })) { throw "PHP's folder: $($data.folders | ConvertTo-Json)" }
    if ($data.cache_bytes -le 0) { throw 'the download cache is empty' }
    Expect '"memory_bytes"' (Kiln daemon call footprint.get)
}
Check 'kiln requests shop: the access log gives its count, median and slowest requests (ADR 0065)' {
    ShopPage
    $data = ((Kiln --json requests shop) -split "`n" | Where-Object { $_ } | Select-Object -Last 1 | ConvertFrom-Json).data
    $site = $data.sites | Where-Object { $_.host -eq 'shop.test' }
    if (-not $site -or $site.count -lt 1) { throw "no requests for shop.test: $($data | ConvertTo-Json -Depth 4)" }
    # The last day by hour, for the site's overview (P4C-05): this run's requests are this hour's.
    if (@($site.hours).Length -ne 24 -or $site.hours[23] -lt 1) { throw "hours: $($site.hours -join ',')" }
    if ($site.statuses.'2xx' -lt 1) { throw "statuses: $($site.statuses | ConvertTo-Json -Compress)" }
    if ($site.median_ms -le 0 -or -not $site.slowest[0].uri) { throw "figures: $($site | ConvertTo-Json -Depth 4)" }
    if ($data.sites | Where-Object { $_.host -ne 'shop.test' }) { throw 'another site in a one-site answer' }
    Expect '"median_ms"' (Kiln daemon call requests.get '{\"host\":\"shop.test\"}')
    $refused = (& $Kiln daemon call requests.get '{\"host\":\"--all\"}' 2>&1 | Out-String)
    if ($refused -notmatch "isn't a site's name") { throw "a flag reached the command line:`n$refused" }
    $global:LASTEXITCODE = 0
}
function McpSession([string[]] $messages) {
    @($messages | & $Kiln mcp 2>$null | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
}
Check 'kiln mcp: an MCP session reads sites; changes refused until allowed, then made (ADR 0066)' {
    $init = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ci","version":"1"}}}'
    $restart = '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"kiln_service_restart","arguments":{"name":"mailpit-1"}}}'
    $replies = McpSession @($init, '{"jsonrpc":"2.0","method":"notifications/initialized"}',
        '{"jsonrpc":"2.0","id":2,"method":"tools/list"}',
        '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"kiln_sites","arguments":{}}}', $restart)
    if ($replies.Count -ne 4) { throw "expected 4 replies, got $($replies.Count)" }
    if ($replies[0].result.serverInfo.name -ne 'kiln') { throw "initialize: $($replies[0] | ConvertTo-Json -Depth 5)" }
    if ($replies[1].result.tools.name -contains 'kiln_service_restart') { throw 'change tools listed while changes are off' }
    if ($replies[2].result.content[0].text -notmatch 'shop\.test') { throw "kiln_sites: $($replies[2].result.content[0].text)" }
    if (-not $replies[3].result.isError) { throw 'a restart went through with changes off' }
    Kiln mcp allow-changes on | Out-Null
    try {
        $replies = McpSession @($init, $restart)
        if ($replies[1].result.isError) { throw "restart with changes allowed: $($replies[1].result.content[0].text)" }
        if ((MailTotal) -lt 0) { throw "Mailpit isn't answering after the restart" }
    } finally { Kiln mcp allow-changes off | Out-Null }
}
Check 'kiln mcp access isolate (ADR 0100): two worktrees with their own databases made, tested and rolled back by an assistant; the main site''s left alone; what it did is recorded' {
    $agents = Join-Path $projects 'agents'
    robocopy $shop $agents /E /XJ /NFL /NDL /NJH /NJS /XD vendor node_modules /XF .env | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed ($LASTEXITCODE)" }
    $global:LASTEXITCODE = 0
    $ask = {
        param([object[]] $calls)
        $id = 1
        $messages = @('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"scenario","version":"1"}}}')
        foreach ($c in $calls) { $id++; $messages += (@{ jsonrpc = '2.0'; id = $id; method = 'tools/call'; params = @{ name = $c[0]; arguments = $c[1] } } | ConvertTo-Json -Compress -Depth 6) }
        $replies = McpSession $messages
        if ($replies.Count -ne $calls.Count + 1) { throw "expected $($calls.Count + 1) replies, got $($replies.Count)" }
        $replies | Select-Object -Skip 1 | ForEach-Object { $_.result }
    }
    $rows = { param($db) [int] [regex]::Match((Client 'mysql-8.4' $db 'SELECT COUNT(*) FROM users;'), '(?m)^\s*(\d+)').Groups[1].Value }
    $insert = { param($db, $name) Client 'mysql-8.4' $db "INSERT INTO users (name, email, password) VALUES ('$name', '$name@kiln.invalid', 'x');" | Out-Null }
    try {
        Kiln init $agents --db mysql-8.4 --no-build --yes | Out-Null
        # Tests without a database of their own: on the main site they would empty its.
        $xml = Join-Path $agents 'phpunit.xml'
        # Without APP_ENV there, a .env.testing looks like a way out and isn't read.
        Set-Content $xml -Encoding ascii -Value (Get-Content $xml | Where-Object { $_ -notmatch 'name="(DB_|APP_ENV)' })
        Set-Content (Join-Path $agents '.env.testing') -Encoding ascii -Value ((Get-Content (Join-Path $agents '.env') | Where-Object { $_ -notmatch '^DB_' }) + 'DB_CONNECTION=sqlite' + 'DB_DATABASE=:memory:')
        Set-Content (Join-Path $agents 'tests\Feature\WipeTest.php') -Encoding ascii -Value '<?php namespace Tests\Feature; class WipeTest extends \Tests\TestCase { use \Illuminate\Foundation\Testing\RefreshDatabase; public function test_wipe(): void { $this->assertSame(0, \App\Models\User::count()); } }'
        foreach ($a in @('init', '-q', '-b', 'main'), @('config', 'user.email', 'ci@kiln.invalid'), @('config', 'user.name', 'Kiln CI'), @('add', '-A'), @('commit', '-q', '-m', 'first')) { & git -C $agents @a 2>&1 | Out-Null }
        $global:LASTEXITCODE = 0
        & $insert 'agents' 'main'

        $add = { param($branch, $db) , @('kiln_worktree_add', @{ site = 'agents'; branch = $branch; database = $db }) }
        $said = @(& $ask @(& $add 'one' 'empty'))
        if (-not $said[0].isError) { throw 'a worktree was made while assistants may only read' }
        Kiln mcp access isolate | Out-Null
        $said = @(& $ask @((& $add 'one' 'empty'), (& $add 'two' 'copy'), (& $add 'three' 'shared'),
                @('kiln_run_tests', @{ site = 'agents' }), @('kiln_run_tests', @{ site = 'one.agents'; filter = 'WipeTest' }),
                @('kiln_database_snapshot', @{ service = 'mysql-8.4'; database = 'agents_two' })))
        foreach ($i in 0, 1, 4, 5) { if ($said[$i].isError) { throw "call $($i): $($said[$i].content[0].text)" } }
        if (-not $said[2].isError -or $said[2].content[0].text -notmatch 'needs `change`') { throw "a shared database: $($said[2].content[0].text)" }
        if (-not $said[3].isError -or $said[3].content[0].text -notmatch 'the database of agents\.test') { throw "tests on the main database: $($said[3].content[0].text)" }
        if ("$(& $rows 'agents') $(& $rows 'agents_one') $(& $rows 'agents_two')" -ne '1 0 1') { throw 'a worktree reached another database' }

        # Its own database goes back; the main one, with a snapshot of it there, doesn't.
        & $insert 'agents_two' 'two'
        Kiln db snapshot mysql-8.4 agents | Out-Null
        $files = (& $Kiln --json db snapshots mysql-8.4 | Select-Object -Last 1 | ConvertFrom-Json).data.snapshots
        $of = { param($db) ($files | Where-Object { $_.database -eq $db } | Select-Object -First 1).file }
        $said = @(& $ask @(@('kiln_database_rollback', @{ service = 'mysql-8.4'; snapshot = (& $of 'agents_two') }), @('kiln_database_rollback', @{ service = 'mysql-8.4'; snapshot = (& $of 'agents') })))
        if ($said[0].isError) { throw "its own rollback: $($said[0].content[0].text)" }
        if (-not $said[1].isError) { throw 'the main database was rolled back by an assistant that may not' }
        if ("$(& $rows 'agents') $(& $rows 'agents_one') $(& $rows 'agents_two')" -ne '1 0 1') { throw 'after the rollback' }

        $said = @(& $ask @(@('kiln_worktree_remove', @{ site = 'agents'; branch = 'one'; delete_database = $true }), @('kiln_worktree_remove', @{ site = 'agents'; branch = 'two'; delete_database = $true })))
        foreach ($s in $said) { if ($s.isError) { throw $s.content[0].text } }
        $left = (& $Kiln --json db list mysql-8.4 | Select-Object -Last 1 | ConvertFrom-Json).data.databases.name | Where-Object { $_ -like 'agents*' }
        if (($left -join ' ') -ne 'agents' -or (& $rows 'agents') -ne 1) { throw "left: $($left -join ', ')" }
        $record = Kiln logs assistants
        foreach ($text in 'scenario/1', 'kiln_worktree_add', 'refused: needs change', ' done') { Expect $text $record }
    } finally {
        & $Kiln mcp access read 2>&1 | Out-Null
        foreach ($name in 'agents', 'one.agents', 'two.agents') { & $Kiln unlink $name 2>&1 | Out-Null }
        foreach ($db in 'agents', 'agents_one', 'agents_two') { & $Kiln --json --confirmed db drop mysql-8.4 $db 2>&1 | Out-Null }
        $global:LASTEXITCODE = 0
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $agents, "$agents-one", "$agents-two"
    }
}
Check 'kiln updates: PHP patches from windows.php.net; GitHub only once turned on (ADR 0064)' {
    $last = { param($out) ($out -split "`n" | Where-Object { $_ } | Select-Object -Last 1 | ConvertFrom-Json).data }
    $data = & $last (Kiln --json updates)
    if (-not $data.php -or -not $data.php[0].newest) { throw "no PHP in: $($data | ConvertTo-Json -Depth 4)" }
    if ($data.kiln.checking) { throw 'checking GitHub is on by default' }
    Kiln updates check-kiln on | Out-Null
    $data = & $last (Kiln --json updates)
    if (-not $data.kiln.checking) { throw "check-kiln on didn't take: $($data.kiln | ConvertTo-Json)" }
    Kiln updates check-kiln off | Out-Null
    Expect '"checking": false' (Kiln daemon call updates.check)
    # The app's own read asks nobody while it's off (ADR 0096); a check by hand asks once.
    Expect '"latest": null' (Kiln daemon call updates.kiln)
    $data = & $last (Kiln --json updates check)
    if ($data.kiln.checking -or -not ($data.kiln.latest -or $data.kiln.error)) { throw "updates check: $($data.kiln | ConvertTo-Json)" }
    if ($data.kiln.can_install) { throw 'a build says it can update itself' }
    $out = & $Kiln updates install --yes 2>&1 | Out-String
    $code = $LASTEXITCODE
    $global:LASTEXITCODE = 0   # refused, as it should be: not this check's failure
    if (-not $code -or $out -notmatch "wasn't installed with its setup") { throw "a build tried to update itself: $out" }
}
Save-Downloads
Check 'kiln cache clear: the download cache is emptied; what is installed keeps working' {
    $out = (Kiln --json cache clear) -split "`n" | Where-Object { $_ } | Select-Object -Last 1 | ConvertFrom-Json
    if ($out.data.freed_bytes -le 0) { throw "nothing freed: $($out | ConvertTo-Json)" }
    $left = ((Kiln --json footprint) -split "`n" | Where-Object { $_ } | Select-Object -Last 1 | ConvertFrom-Json).data.cache_bytes
    if ($left -ne 0) { throw "$left bytes left in the cache" }
    ShopPage
}

Check 'kiln --json sites: JSON Lines ending in one result, with the sites as data' {
    $lines = @(& $Kiln --json sites)
    if ($LASTEXITCODE -ne 0) { throw "exit code $LASTEXITCODE`n$($lines -join "`n")" }
    $events = JsonLines $lines
    $last = $events[-1]
    if ($last.type -ne 'result' -or -not $last.ok) { throw "last line: $($lines[-1])" }
    if (-not ($last.data.sites | Where-Object { $_.host -eq 'shop.test' })) { throw "no shop.test in: $($lines[-1])" }
}
Check 'kiln --json undo without --confirmed: asks, stops with exit code 3, changes nothing' {
    $before = Kiln history
    $lines = @(& $Kiln --json undo)
    $code = $LASTEXITCODE
    $global:LASTEXITCODE = 0
    if ($code -ne 3) { throw "exit code $code`n$($lines -join "`n")" }
    $events = JsonLines $lines
    if (-not ($events | Where-Object { $_.type -eq 'confirm' })) { throw "no confirm event:`n$($lines -join "`n")" }
    if (-not $events[-1].needs_confirmation) { throw "last line: $($lines[-1])" }
    if ((Kiln history) -ne $before) { throw 'history changed' }
}
Check 'API v2: kiln.hello says 2; sites, services and the catalog are read through kiln --json' {
    Expect '"api": 2' (Kiln daemon call kiln.hello)
    Expect '"shop.test"' (Kiln daemon call sites.list)
    Expect '"mailpit-1"' (Kiln daemon call services.list)
    Expect '"mailpit"' (Kiln daemon call services.catalog)
    # A service's databases for its page (ADR 0068).
    Expect '"shop"' (Kiln daemon call services.databases '{\"name\":\"mysql-8.4\"}')
}
}

if (Runs 'daemon') {
Say '== Names without the hosts file (ADR 0078)'
# Left on: the uninstall at the end must take the rule out again (the snapshots compare it).
Check 'kiln dns on: Kiln''s rule added through the helper, kilnd answers, any .test name reaches this PC' {
    $out = Kiln dns on --yes
    Expect 'Every name under .test now reaches this PC' $out
    $rule = Get-DnsClientNrptRule | Where-Object { $_.Namespace -contains '.test' }
    if (-not $rule -or $rule.Comment -ne 'Kiln (ADR 0078)' -or ($rule.NameServers -join ',') -ne '127.0.0.1') { throw "rule: $($rule | Out-String)" }
    Clear-DnsClientCache
    $ips = [Net.Dns]::GetHostAddresses('any-name-at-all.test') | ForEach-Object { $_.ToString() }
    if ($ips -notcontains '127.0.0.1') { throw "any-name-at-all.test: $($ips -join ', ')" }
    $site = ((& $Kiln --json sites | Select-Object -Last 1 | ConvertFrom-Json).data.sites | Where-Object { $_.host -eq 'shop.test' })
    if (-not $site.in_hosts) { throw 'shop.test still reported as missing from the hosts file' }
    Expect 'Kiln answers names under its TLD' (Kiln dns status)
    Expect 'every .test name answered by Kiln' (Kiln history)
    # Undone from History, the rule goes and Kiln says names come from the hosts file again.
    $op = [regex]::Match($out, 'operation #(\d+)').Groups[1].Value
    Kiln undo $op --yes | Out-Null
    if (Get-DnsClientNrptRule | Where-Object { $_.Namespace -contains '.test' }) { throw 'the rule is still there after undo' }
    Expect 'Names come from the hosts file' (Kiln dns status)
    # On again, for uninstall to take out.
    Expect 'Every name under .test now reaches this PC' (Kiln dns on --yes)
}
Check 'jobs: a preview stops at its confirmation, an apply runs, uninstall is refused' {
    $before = Kiln history
    $id = ((Kiln daemon call jobs.start '{\"args\":[\"undo\"],\"mode\":\"preview\"}') | ConvertFrom-Json).job
    $job = WaitJob $id
    if (-not $job.finished.needs_confirmation) { throw "the preview didn't stop at its confirmation: $($job | ConvertTo-Json -Depth 6)" }
    if (-not ($job.events | Where-Object { $_.type -eq 'confirm' })) { throw "no confirm event: $($job | ConvertTo-Json -Depth 6)" }
    if ((Kiln history) -ne $before) { throw 'a preview changed the history' }
    $id = ((Kiln daemon call jobs.start '{\"args\":[\"service\",\"restart\",\"mailpit-1\"],\"mode\":\"apply\"}') | ConvertFrom-Json).job
    $job = WaitJob $id
    if (-not $job.finished.ok) { throw "the restart job failed: $($job | ConvertTo-Json -Depth 6)" }
    if ((MailTotal) -ne 2) { throw "Mailpit has $(MailTotal) message(s) after the job" }
    $refused = (& $Kiln daemon call jobs.start '{\"args\":[\"uninstall\"],\"mode\":\"apply\"}' 2>&1 | Out-String)
    if ($refused -notmatch "can't be run through the API") { throw "uninstall wasn't refused:`n$refused" }
    $refused = (& $Kiln daemon call jobs.start '{\"args\":[\"php\",\"install\",\"8.4\"],\"mode\":\"preview\"}' 2>&1 | Out-String)
    if ($refused -notmatch 'without asking') { throw "a preview of a change that doesn't ask went through:`n$refused" }
    $global:LASTEXITCODE = 0
}
Check 'a service defined through the API (ADR 0115): only from staged text, and kept only as the question showed it' {
    # The program from the check further up again, in a folder with a space in its name.
    $own = Join-Path $dir 'own tools'
    New-Item -ItemType Directory -Force $own | Out-Null
    Copy-Item (Get-ChildItem "$env:LOCALAPPDATA\Kiln\services\bin\mailpit" -Recurse -Filter 'kiln-mailpit.exe' | Select-Object -First 1).FullName (Join-Path $own 'post office.exe')
    # Windows PowerShell passes neither quotes nor the spaces between them on as they are.
    function AsArgument($params) { ($params | ConvertTo-Json -Compress -Depth 5).Replace(' ', '\u0020') -replace '(\\*)"', '$1$1\"' }
    function Api($method, $params) { Kiln daemon call $method (AsArgument $params) | ConvertFrom-Json }
    function Stage($name) {
        $text = "name = '$name'`nprogram = '$own\post office.exe'`nargs = ['--smtp', '127.0.0.1:{port}', '--listen', '127.0.0.1:{port.http}', '--database', '{data}/mail.db']`n[ports]`nmain = 26026`nhttp = 29026`n"
        (Api 'config.stage' @{ text = $text }).token
    }
    function Job($jobArgs, $mode) { WaitJob (Api 'jobs.start' @{ args = @($jobArgs); mode = $mode }).job }
    $kept = "$env:APPDATA\Kiln\services\post-office.toml"
    try {
        $token = Stage 'Post office'
        $define = 'service', 'define', '--staged', $token, '--kind', 'post-office'
        $asked = Job $define 'preview'
        if (-not $asked.finished.needs_confirmation) { throw "it didn't ask: $($asked | ConvertTo-Json -Depth 6)" }
        # All of it is shown, the space in its path in quotes.
        $runs = ($asked.events | Where-Object { $_.type -eq 'preview' }).changes | Where-Object { $_.target -eq 'Runs' }
        if (-not $runs.after.StartsWith("`"$own\post office.exe`" --smtp")) { throw "shown as: $($runs.after)" }
        if (-not ($asked.events | Where-Object { $_.text -like 'It runs as you*' })) { throw 'it does not say that it runs as you' }
        $shown = ($asked.events | Where-Object { $_.type -eq 'confirm' }).with
        # A yes to nothing, and a yes to another text, keep nothing.
        $other = 'service', 'define', '--staged', (Stage 'Something else'), '--kind', 'post-office'
        foreach ($try in $define, ($other + $shown)) {
            $job = Job $try 'apply'
            if ($job.finished.ok -or $job.finished.last.message -notmatch "isn't what was shown") { throw "kept all the same: $($job | ConvertTo-Json -Depth 6)" }
        }
        # Nor does a file: it isn't even read.
        $params = AsArgument @{ args = @('service', 'define', "$own\x.toml"); mode = 'preview' }
        $refused = & $Kiln daemon call jobs.start $params 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        if ($refused -notmatch 'staged text') { throw "a file went through: $refused" }
        if (Test-Path $kept) { throw 'kept without a yes to it' }
        $job = Job ($define + $shown) 'apply'
        if (-not $job.finished.ok -or -not (Test-Path $kept)) { throw "not kept: $($job | ConvertTo-Json -Depth 6)" }
        if (Test-Path "$env:LOCALAPPDATA\Kiln\staged\$token.txt") { throw 'the staged text is still there' }
        # The form is filled from this.
        $said = (Api 'services.definition' @{ kind = 'post-office' }).said
        if ($said.program -ne "$own\post office.exe" -or $said.args.Count -ne 6 -or $said.ports[0][0] -ne 'main') { throw "read back as: $($said | ConvertTo-Json -Depth 5)" }
        $job = Job ('service', 'add', 'post-office') 'apply'
        if (-not $job.finished.ok) { throw "not added: $($job | ConvertTo-Json -Depth 6)" }
        $web = curl.exe -sS -o NUL -w '%{http_code}' --max-time 20 http://127.0.0.1:29026/
        if ($web -ne '200') { throw "its page answered $web" }
    } finally {
        if (Test-Path $kept) {
            & $Kiln service remove post-office --delete-data 2>&1 | Out-Null
            & $Kiln service undefine post-office --yes 2>&1 | Out-Null
            $global:LASTEXITCODE = 0
        }
    }
    if (Test-Path $kept) { throw 'not forgotten' }
}
Check 'kiln run (ADR 0084): a site''s artisan with its PHP, nothing but its own tools, a failure fails; a run job stops with the php it started, and only run jobs stop' {
    Expect 'Laravel Version' (Kiln run shop artisan about)
    $refused = & $Kiln run shop php -v 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    Expect "isn't artisan, composer or a tool" $refused
    $list = (& $Kiln --json run shop --list | Select-Object -Last 1 | ConvertFrom-Json).data
    if (-not $list.artisan -or -not ($list.suggested | Where-Object { $_.args[0] -eq 'artisan' -and $_.args[1] -eq 'migrate:status' })) { throw "kiln run --list: $($list | ConvertTo-Json -Depth 5)" }
    $bad = & $Kiln run shop artisan kiln:no-such-command 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0) { throw "a failing command succeeded:`n$bad" }
    $global:LASTEXITCODE = 0
    Expect 'exited with code' $bad

    # Through the API, as the app runs it: lines stream, and Stop ends it with its php.
    function Stoppable { @(Get-CimInstance Win32_Process -Filter "Name='php.exe'" | Where-Object { $_.CommandLine -match 'kilnstopme' }) }
    $id = ((Kiln daemon call jobs.start '{\"args\":[\"run\",\"shop\",\"artisan\",\"tinker\",\"--execute\",\"sleep(300);//kilnstopme\"],\"mode\":\"apply\"}') | ConvertFrom-Json).job
    $deadline = (Get-Date).AddSeconds(60)
    while (-not (Stoppable) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    if (-not (Stoppable)) { throw "the run job's php never started: $(Kiln daemon call jobs.get ('{\"job\":' + $id + '}'))" }
    $listed = (Kiln daemon call jobs.list | ConvertFrom-Json) | Where-Object { $_.job -eq $id }
    if (-not $listed.stoppable) { throw "a running run job isn't stoppable: $($listed | ConvertTo-Json -Depth 4)" }
    Kiln daemon call jobs.stop ('{\"job\":' + $id + '}') | Out-Null
    $job = WaitJob $id
    if ($job.finished.ok -or $job.finished.last.message -ne 'stopped') { throw "the stopped job: $($job.finished | ConvertTo-Json -Depth 5)" }
    Start-Sleep -Seconds 2
    if (Stoppable) { throw "php was left running after Stop: $((Stoppable).CommandLine)" }
    $again = & $Kiln daemon call jobs.stop ('{\"job\":' + $id + '}') 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    Expect 'has ended' $again
}
Check 'public/hot without its Vite (I-110): a command that leaves it takes it away again, and the site check reports one' {
    $hot = Join-Path $shop 'public\hot'
    if (Test-Path $hot) { throw 'the shop already has a public/hot' }
    try {
        $out = Kiln run shop artisan tinker --execute 'file_put_contents(public_path(chr(104).chr(111).chr(116)), chr(104).chr(116).chr(116).chr(112).chr(58).chr(47).chr(47).chr(49).chr(50).chr(55).chr(46).chr(48).chr(46).chr(48).chr(46).chr(49).chr(58).chr(53).chr(57).chr(57).chr(57));'
        Expect 'http://127.0.0.1:5999) was removed' $out
        if (Test-Path $hot) { throw 'public/hot was left behind' }
        [IO.File]::WriteAllText($hot, 'https://shop.test:5999')
        $report = & $Kiln doctor shop 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect 'ask Vite at https://shop.test:5999' $report
        # One that was there before a command isn't that command's to remove.
        Kiln run shop artisan about | Out-Null
        if (-not (Test-Path $hot)) { throw 'a public/hot from before the command was removed' }
    } finally { Remove-Item $hot -ErrorAction SilentlyContinue }
}
Check 'kiln code (ADR 0085): an editor found on PATH, chosen, opening a file at a line; nothing outside the site opens' {
    # A stand-in "Zed": a harmless Windows program under Zed's name, first on PATH.
    $fake = Join-Path $env:RUNNER_TEMP 'fake-editor'
    New-Item -ItemType Directory -Force $fake | Out-Null
    Copy-Item "$env:SystemRoot\System32\whoami.exe" (Join-Path $fake 'zed.exe') -Force
    $oldPath = $env:PATH
    $env:PATH = "$fake;$env:PATH"
    try {
        Expect 'zed' (Kiln editor)
        Expect 'Sites open in Zed now' (Kiln editor use zed)
        $json = (& $Kiln --json editor | Select-Object -Last 1 | ConvertFrom-Json).data
        if ($json.chosen -ne 'zed' -or $json.using -ne 'zed') { throw "kiln editor --json: $($json | ConvertTo-Json -Depth 4)" }
        Expect 'at line 3 in Zed' (Kiln code shop --goto routes/web.php:3)
        Expect 'in Zed' (Kiln code shop)
        $outside = & $Kiln code shop --goto ..\..\Windows\win.ini 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        if ($outside -notmatch "isn't inside the site's folder|cannot open") { throw "a file outside the site opened:`n$outside" }
        $refused = & $Kiln editor use notepadplusplus 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect "doesn't know the editor" $refused
    } finally {
        & $Kiln editor use auto 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        $env:PATH = $oldPath
    }
}
Check 'kiln app enable: the login item starts the app in the tray; undo puts back what was there (ADR 0054 §6)' {
    # This job doesn't build the app: for the login item, a stand-in file next to kiln is enough.
    $app = Join-Path (Split-Path $Kiln) 'kiln-desktop.exe'
    $standIn = -not (Test-Path $app)
    if ($standIn) { Copy-Item (Join-Path (Split-Path $Kiln) 'kilnd.exe') $app }
    $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    try {
        $before = (Get-ItemProperty $run -Name Kiln -ErrorAction SilentlyContinue).Kiln
        Kiln app enable --yes | Out-Null
        $now = (Get-ItemProperty $run -Name Kiln -ErrorAction SilentlyContinue).Kiln
        if ($now -ne "`"$app`" --background") { throw "the Run value is: $now" }
        Expect "Kiln's app" (Kiln daemon status)
        Expect "Kiln's app (in the tray) starts at login" (Kiln history)
        Kiln undo --yes | Out-Null
        $after = (Get-ItemProperty $run -Name Kiln -ErrorAction SilentlyContinue).Kiln
        if ($after -ne $before) { throw "undo left '$after', not '$before'" }
    } finally {
        if ($standIn) { Remove-Item $app -ErrorAction SilentlyContinue }
    }
}
Check 'the services supervisor crashes: the daemon brings every service back' {
    # Kiln's own record of it: the first line of its PID file.
    $pidFile = "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.pid"
    $supervisor = [int]((Get-Content $pidFile -TotalCount 1) -as [int])
    if (-not $supervisor -or -not (Get-Process -Id $supervisor -ErrorAction SilentlyContinue)) {
        throw "no services supervisor running (PID file: $(Get-Content $pidFile -Raw -ErrorAction SilentlyContinue))"
    }
    # Which process serves Mailpit before the crash: it must be gone after it (I-96).
    $owner = (Get-NetTCPConnection -LocalPort $script:http -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1).OwningProcess
    Stop-Process -Id $supervisor -Force
    $deadline = (Get-Date).AddSeconds(5)
    while ($owner -and (Get-Process -Id $owner -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
    if ($owner -and (Get-Process -Id $owner -ErrorAction SilentlyContinue)) {
        $p = Get-CimInstance Win32_Process -Filter "ProcessId=$owner"
        Say "     Mailpit (PID $owner, parent $($p.ParentProcessId)) outlived its supervisor: $($p.CommandLine)"
        Get-Content "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.log" -Tail 15 -ErrorAction SilentlyContinue | ForEach-Object { Say "     supervisor: $_" }
        Get-Content "$env:LOCALAPPDATA\Kiln\logs\kilnd.log" -Tail 15 -ErrorAction SilentlyContinue | ForEach-Object { Say "     kilnd: $_" }
        throw 'Mailpit still runs: the crash took nothing down'
    }
    $deadline = (Get-Date).AddSeconds(90)
    do {
        Start-Sleep -Seconds 3
        $back = Test-NetConnection 127.0.0.1 -Port $script:http -InformationLevel Quiet -WarningAction SilentlyContinue
    } until ($back -or (Get-Date) -gt $deadline)
    # What happened, in the scenario's log whichever way it went.
    Say "     killed supervisor PID $supervisor; now: $(Get-Content $pidFile -TotalCount 1 -ErrorAction SilentlyContinue)"
    Get-Content "$env:LOCALAPPDATA\Kiln\logs\kilnd.log" -Tail 12 -ErrorAction SilentlyContinue | ForEach-Object { Say "     kilnd: $_" }
    Get-Content "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.log" -Tail 8 -ErrorAction SilentlyContinue | ForEach-Object { Say "     supervisor: $_" }
    if (-not $back) { throw 'not back after 90 s' }
    if ((MailTotal) -ne 2) { throw "Mailpit is back with $(MailTotal) message(s)" }
    # The restart is counted once `kiln services resume` returns, after the slower databases
    # are ready too, which is after Mailpit is back.
    $deadline = (Get-Date).AddSeconds(120)
    do {
        Start-Sleep -Seconds 3
        $status = Kiln daemon status
    } until ($status -match 'Services restarted by the daemon: 1' -or (Get-Date) -gt $deadline)
    if ($status -notmatch 'Services restarted by the daemon: 1') {
        Get-Content "$env:LOCALAPPDATA\Kiln\logs\kilnd.log" -Tail 20 -ErrorAction SilentlyContinue | ForEach-Object { Say "     kilnd: $_" }
        Get-Content "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.log" -Tail 10 -ErrorAction SilentlyContinue | ForEach-Object { Say "     supervisor: $_" }
    }
    Expect 'Services restarted by the daemon: 1' $status
    Expect "Services: $inDaemon of $inDaemon running" $status
}
if (Get-Command go -ErrorAction SilentlyContinue) {
    Check 'a project''s app has a supervisor of its own (ADR 0102): killed, the daemon brings the app back, and the services never notice' {
        $services = Get-Content "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.pid" -TotalCount 1
        Kiln link stock --path (Join-Path $apps 'stock') --secure | Out-Null
        Kiln app start stock --yes | Out-Null
        $app = AppOf 'stock.test'
        $pidFile = "$env:LOCALAPPDATA\Kiln\processes\supervisor\supervisor.pid"
        $owner = ListenerOn $app.port
        Stop-Process -Id ([int](Get-Content $pidFile -TotalCount 1)) -Force
        $deadline = (Get-Date).AddSeconds(90)
        do { Start-Sleep -Seconds 1; $now = ListenerOn $app.port } until (($now -and $now -ne $owner) -or (Get-Date) -gt $deadline)
        if (-not $now -or $now -eq $owner) {
            Get-Content "$env:LOCALAPPDATA\Kiln\logs\kilnd.log" -Tail 12 -ErrorAction SilentlyContinue | ForEach-Object { Say "     kilnd: $_" }
            throw 'the app is not back after 90 s'
        }
        if ((Get-Content "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.pid" -TotalCount 1) -ne $services) { throw 'the services were restarted too' }
        if ((MailTotal) -ne 2) { throw "Mailpit has $(MailTotal) message(s)" }
        Kiln unlink stock | Out-Null
        if (ListenerOn $app.port) { throw 'its app outlived its site' }
    }
}
# A reboot, as far as a runner can have one: every process of Kiln's gone, the services'
# supervisor leaving its PID file behind, then the daemon starting as it does at login.
Check 'after a reboot (daemon and supervisor gone, daemon started as at login): services come back' {
    Kiln daemon stop | Out-Null
    $pidFile = "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.pid"
    Stop-Process -Id ([int](Get-Content $pidFile -TotalCount 1)) -Force
    Start-Sleep -Seconds 2
    if (Test-NetConnection 127.0.0.1 -Port $script:http -InformationLevel Quiet -WarningAction SilentlyContinue) {
        throw 'Mailpit still answers'
    }
    Kiln daemon start | Out-Null
    $deadline = (Get-Date).AddSeconds(150)
    do {
        Start-Sleep -Seconds 3
        $status = Kiln daemon status
    } until ($status -match 'Services restarted by the daemon: 1' -or (Get-Date) -gt $deadline)
    if ($status -notmatch 'Services restarted by the daemon: 1') {
        Get-Content "$env:LOCALAPPDATA\Kiln\logs\kilnd.log" -Tail 20 -ErrorAction SilentlyContinue | ForEach-Object { Say "     kilnd: $_" }
        Get-Content "$env:LOCALAPPDATA\Kiln\services\supervisor\supervisor.log" -Tail 10 -ErrorAction SilentlyContinue | ForEach-Object { Say "     supervisor: $_" }
    }
    Expect 'Services restarted by the daemon: 1' $status
    Expect "Services: $inDaemon of $inDaemon running" $status
    if ((MailTotal) -ne 2) { throw "Mailpit is back with $(MailTotal) message(s)" }
}
Check 'Windows shutting down (ADR 0094): the databases close by themselves, nothing is restarted meanwhile, and all come back' {
    # A runner has no desktop session to end: its supervisor's hidden window is sent what Windows sends.
    Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class KilnSession {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
    // Text, not bool: Windows PowerShell's binder fails on a bool here.
    public static string End(uint pid) {
        IntPtr window = IntPtr.Zero, result;
        while ((window = FindWindowEx(IntPtr.Zero, window, "KilnSessionEnd", null)) != IntPtr.Zero) {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner != pid) continue;
            SendMessageTimeout(window, 0x11, IntPtr.Zero, IntPtr.Zero, 0, 5000, out result);
            if (result == IntPtr.Zero) return "it stood in the way";
            SendMessageTimeout(window, 0x16, (IntPtr)1, IntPtr.Zero, 0, 60000, out result);
            return "heard";
        }
        return "it has no window that hears it";
    }
}
'@
    $services = "$env:LOCALAPPDATA\Kiln\services"
    $log = "$services\supervisor\supervisor.log"
    $supervisor = Get-Process -Id ([int](Get-Content "$services\supervisor\supervisor.pid" -TotalCount 1))
    $from = @(Get-Content $log).Count
    $logs = Get-ChildItem $services -Directory | Where-Object Name -match '^(mysql|mariadb|postgres|redis)-' |
        ForEach-Object { Get-ChildItem $_.FullName -File -Filter '*.log' }
    $sizes = @{}
    foreach ($file in $logs) { $sizes[$file.FullName] = $file.Length }
    $heard = [KilnSession]::End($supervisor.Id)
    if ($heard -ne 'heard') { throw "Windows shutting down, to the services supervisor: $heard" }
    if (-not $supervisor.WaitForExit(10000)) { throw 'the supervisor did not end' }
    $said = @(Get-Content $log) | Select-Object -Skip $from
    $said | ForEach-Object { Say "     $_" }
    $all = $said -join "`n"
    if ($all -match 'restarting in') { throw 'something was restarted while Windows shut down' }
    # Each database's own words for a clean stop, in what it logged since.
    $words = @{ mysql = 'Shutdown complete'; mariadb = 'Shutdown complete'; postgres = 'database system is shut down'; redis = 'ready to exit' }
    foreach ($group in ($logs | Group-Object { $_.Directory.Name })) {
        $new = ($group.Group | ForEach-Object {
                $stream = [IO.File]::Open($_.FullName, 'Open', 'Read', 'ReadWrite, Delete')
                try { [void]$stream.Seek([Math]::Min($sizes[$_.FullName], $stream.Length), 'Begin'); (New-Object IO.StreamReader $stream).ReadToEnd() } finally { $stream.Dispose() }
            }) -join "`n"
        $kind = ($group.Name -split '-')[0]
        if ($new -notmatch $words[$kind]) { throw "$($group.Name) didn't close by itself; it said:`n$new" }
    }
    # Not a stop by the user: the daemon brings them back, as at the next sign-in.
    $deadline = (Get-Date).AddSeconds(150)
    do {
        Start-Sleep -Seconds 3
        $status = Kiln daemon status
    } until ($status -match 'Services restarted by the daemon: 2' -or (Get-Date) -gt $deadline)
    Expect 'Services restarted by the daemon: 2' $status
    Expect "Services: $inDaemon of $inDaemon running" $status
}
Check 'daemon stop' { Kiln daemon stop | Out-Null }
}

# Kiln has a MySQL in each group; these run on servers of their own with its programs.
if (Runs 'daemon') {
Say '== The real kiln on throwaway MySQL servers'
Check 'tests/databases.rs: the real kiln against throwaway MySQL servers' {
    $env:KILN_TEST_MYSQL = (Get-ChildItem "$env:LOCALAPPDATA\Kiln\services\bin\mysql" -Directory | Select-Object -First 1).FullName
    Run-Built 'databases' 15
}
}
if (Runs 'sites') {
Say '== Two changes to one database, on a MySQL Kiln runs'
Check 'tests/database_changes.rs (ADR 0116): two changes to one database at once, and one that is cut off, on a MySQL Kiln runs' {
    $env:KILN_TEST_MYSQL = (Get-ChildItem "$env:LOCALAPPDATA\Kiln\services\bin\mysql" -Directory | Select-Object -First 1).FullName
    Run-Built 'database_changes' 8
}
}

if (Runs 'databases') {
Say '== Data safety: dump and restore (ADR 0049)'
$dumps = Join-Path $dir 'dumps'
New-Item -ItemType Directory -Force $dumps | Out-Null
Check 'kiln db dump mysql-8.4 shop: the Laravel app''s database as a portable .sql file' {
    Expect 'Wrote' (Kiln db dump mysql-8.4 shop --output "$dumps\shop.sql")
    Expect 'CREATE TABLE `migrations`' (Get-Content "$dumps\shop.sql" -Raw)
}
Check 'an existing dump is never overwritten' {
    $out = (& $Kiln db dump mysql-8.4 shop --output "$dumps\shop.sql" 2>&1 | Out-String)
    if ($LASTEXITCODE -eq 0 -or $out -notmatch 'cannot write') { throw "it wrote over the file:`n$out" }
    $global:LASTEXITCODE = 0
}
Check 'kiln db restore mysql-8.4 shop.sql shop_copy: a new database with the same rows' {
    Expect 'Created the database shop_copy' (Kiln db restore mysql-8.4 "$dumps\shop.sql" shop_copy)
    $original = Client 'mysql-8.4' 'shop' 'SELECT COUNT(*) FROM migrations;'
    $copy = Client 'mysql-8.4' 'shop_copy' 'SELECT COUNT(*) FROM migrations;'
    if ($copy -ne $original -or $copy -notmatch '[1-9]') { throw "original:`n$original`ncopy:`n$copy" }
}
Check 'tests/redis.rs and redis_copy.rs (ADR 0113): Redis 8.8 copied into 8.10 key by key, on throwaway servers' {
    $env:KILN_TEST_REDIS = (Get-Item "$env:LOCALAPPDATA\Kiln\services\bin\redis\8.10.*").FullName
    $env:KILN_TEST_REDIS_SOURCE = (Get-Item "$env:LOCALAPPDATA\Kiln\services\bin\redis\8.8.*").FullName
    Run-Built 'redis_copy' 14
    Run-Built 'redis' 4
}
Check 'tests/service_update.rs (ADR 0090): Redis and MariaDB from an older patch to Kiln''s and back, with data' {
    $env:KILN_TEST_DOWNLOADS = "$env:LOCALAPPDATA\Kiln\downloads"
    Run-Built 'service_update' 2 @('redis_there_and_back', 'mariadb_there_and_back')
}
Check 'kiln migrate databases redis-8.8 redis-8.10 (ADR 0113): between Kiln''s own, into a number that is free' {
    Client 'redis-8.8' 9 'SET moved yes' | Out-Null
    $out = Kiln migrate databases redis-8.8 redis-8.10 9 --yes
    Expect 'database 9: copied and verified: 1 key(s)' $out
    Expect 'yes' (Client 'redis-8.10' 9 'GET moved')
    $again = & $Kiln migrate databases redis-8.8 redis-8.10 9 --yes 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    if ($again -notmatch 'mix') { throw "copied over what is there:`n$again" }
}
Check 'tests/mongodb.rs (ADR 0113): MongoDB copied with its own tools, downloaded for it, on throwaway servers' {
    $env:KILN_TEST_MONGODB = (Get-Item "$env:LOCALAPPDATA\Kiln\services\bin\mongodb\9.0.*").FullName
    Run-Built 'mongodb' 6
}
Check 'kiln db restore over a database that holds data (I-116): refused without --yes, a snapshot kept with it' {
    $out = '' | & $Kiln db restore mysql-8.4 "$dumps\shop.sql" shop_copy 2>&1 | Out-String
    $code = $LASTEXITCODE
    $global:LASTEXITCODE = 0
    if ($code -eq 0 -or $out -notmatch '--yes') { throw "it didn't refuse:`n$out" }
    Expect 'before-restore' (Kiln db restore mysql-8.4 "$dumps\shop.sql" shop_copy --yes)
    Expect '--before-restore.sql' (Kiln db snapshots mysql-8.4)
}
Check 'PostgreSQL: pg_dump kiln_ci, restored as kiln_copy' {
    Kiln db dump postgres-18 kiln_ci --output "$dumps\kiln_ci.sql" | Out-Null
    Kiln db restore postgres-18 "$dumps\kiln_ci.sql" kiln_copy | Out-Null
    Expect 'kept' (Client 'postgres-18' 'kiln_copy' 'SELECT v FROM t;')
}
Check 'kiln db dump postgres-18: every database (pg_dumpall)' {
    Kiln db dump postgres-18 --output "$dumps\postgres-all.sql" | Out-Null
    Expect 'kiln_copy' (Get-Content "$dumps\postgres-all.sql" -Raw)
}
Check 'PostgreSQL: a snapshot, and back to it' {
    Kiln db snapshot postgres-18 kiln_copy | Out-Null
    $taken = (Kiln db snapshots postgres-18) -split '\s+' | Where-Object { $_ -like 'kiln_copy--*' } | Select-Object -First 1
    Client 'postgres-18' 'kiln_copy' 'DROP TABLE t;' | Out-Null
    Expect 'is back as of' (Kiln --json --confirmed db rollback postgres-18 $taken)
    Expect 'kept' (Client 'postgres-18' 'kiln_copy' 'SELECT v FROM t;')
}
Check 'that dump loads into an empty PostgreSQL, and is refused where its databases are (I-197)' {
    Kiln service add postgres --version 18 --name postgres-empty | Out-Null
    Kiln db restore postgres-empty "$dumps\postgres-all.sql" --yes | Out-Null
    Expect 'kept' (Client 'postgres-empty' 'kiln_ci' 'SELECT v FROM t;')
    Kiln service remove postgres-empty --delete-data | Out-Null
    $out = & $Kiln db restore postgres-18 "$dumps\postgres-all.sql" --yes 2>&1 | Out-String
    $code = $LASTEXITCODE
    $global:LASTEXITCODE = 0
    # PowerShell breaks a program's errors into lines, also inside a word.
    if ($code -eq 0 -or ($out -replace '\s') -notmatch 'replacesnodatabase') { throw "it wasn't refused:`n$out" }
}
}

if (Runs 'databases') {
Say '== A service''s databases (ADR 0068)'
Check 'kiln db create, list and drop: made, listed with its size, kept when the drop is declined, then gone' {
    Expect 'Created the database kiln_scratch' (Kiln db create mysql-8.4 kiln_scratch)
    $list = JsonLines @(& $Kiln --json db list mysql-8.4)
    $names = $list[-1].data.databases.name
    if ($names -notcontains 'kiln_scratch' -or $names -notcontains 'shop' -or $names -contains 'mysql') { throw "databases: $($names -join ', ')" }
    $declined = @(& $Kiln --json db drop mysql-8.4 kiln_scratch)
    $code = $LASTEXITCODE
    $global:LASTEXITCODE = 0
    if ($code -ne 3) { throw "a drop without --confirmed ended with $code`n$($declined -join "`n")" }
    if ((Client 'mysql-8.4' 'kiln_scratch' 'SELECT 1;') -notmatch '1') { throw 'the declined drop deleted it' }
    Expect 'Deleted the database kiln_scratch' (Kiln --json --confirmed db drop mysql-8.4 kiln_scratch)
    $after = (JsonLines @(& $Kiln --json db list mysql-8.4))[-1].data.databases.name
    if ($after -contains 'kiln_scratch') { throw 'still listed after the drop' }
    $refused = (& $Kiln db create mysql-8.4 'a`;b' 2>&1 | Out-String)
    $global:LASTEXITCODE = 0
    Expect "can't be a database name" $refused
}
Check 'kiln db snapshot and rollback (ADR 0079): a table deleted after the snapshot is back, and the state before is kept too' {
    Kiln db create mysql-8.4 kiln_snap | Out-Null
    try {
        Client 'mysql-8.4' 'kiln_snap' 'CREATE TABLE t (v VARCHAR(20)); INSERT INTO t VALUES (''kept'');' | Out-Null
        Expect 'Snapshot of kiln_snap kept' (Kiln db snapshot mysql-8.4 kiln_snap)
        Client 'mysql-8.4' 'kiln_snap' 'DROP TABLE t;' | Out-Null
        $snaps = (JsonLines @(& $Kiln --json db snapshots mysql-8.4))[-1].data.snapshots | Where-Object { $_.database -eq 'kiln_snap' }
        $file = @($snaps)[0].file
        if (-not $file) { throw 'no snapshot listed' }
        Expect 'is back as of' (Kiln --json --confirmed db rollback mysql-8.4 $file)
        Expect 'kept' (Client 'mysql-8.4' 'kiln_snap' 'SELECT v FROM t;')
        $after = @((JsonLines @(& $Kiln --json db snapshots mysql-8.4))[-1].data.snapshots | Where-Object { $_.database -eq 'kiln_snap' })
        if ($after.Length -lt 2) { throw "the state before the rollback wasn't kept: $($after.file -join ', ')" }
        $refused = (& $Kiln --json --confirmed db rollback mysql-8.4 '..\..\x--20261114-101500.sql' 2>&1 | Out-String)
        $global:LASTEXITCODE = 0
        Expect "isn't one of Kiln's snapshots" $refused
    } finally {
        & $Kiln --json --confirmed db drop mysql-8.4 kiln_snap 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
}
Check 'rollback with GTIDs on, as in MySQL 9.7 (I-112): a new snapshot, one from an older Kiln, and one that does not load' {
    $work = Join-Path $env:RUNNER_TEMP 'kiln-gtid'
    New-Item -ItemType Directory -Force $work | Out-Null
    [IO.File]::WriteAllText((Join-Path $work 'my.cnf'), "[mysqld]`ngtid_mode=ON`nenforce_gtid_consistency=ON`nlog_bin=binlog`n")
    [IO.File]::WriteAllText((Join-Path $work 'none.cnf'), "[mysqld]`n")
    # Only the binary log numbers transactions, and Kiln keeps it off (I-114): this also shows
    # that the user's own settings turn it on.
    Kiln config save service:mysql-8.4 --from (Join-Path $work 'my.cnf') --yes | Out-Null
    try {
        Kiln db create mysql-8.4 kiln_gtid | Out-Null
        Client 'mysql-8.4' 'kiln_gtid' 'CREATE TABLE t (v VARCHAR(20)); INSERT INTO t VALUES (''kept'');' | Out-Null
        $ids = [regex]::Match((Client 'mysql-8.4' 'kiln_gtid' 'SELECT @@GLOBAL.gtid_executed;'), '[0-9a-f-]{36}:[0-9-]+').Value
        if (-not $ids) { throw 'the server gives its transactions no numbers' }
        $out = Kiln db snapshot mysql-8.4 kiln_gtid
        $file = Get-Item ([regex]::Match($out, 'kept as (.+\.sql)\.').Groups[1].Value)
        $sql = [IO.File]::ReadAllText($file.FullName)
        if ($sql -match 'GTID_PURGED') { throw 'the snapshot sets transaction numbers' }
        Client 'mysql-8.4' 'kiln_gtid' 'DROP TABLE t;' | Out-Null
        Expect 'is back as of' (Kiln --json --confirmed db rollback mysql-8.4 $file.Name)
        Expect 'kept' (Client 'mysql-8.4' 'kiln_gtid' 'SELECT v FROM t;')
        # As Kiln 0.1.0 wrote them.
        [IO.File]::WriteAllText($file.FullName, "SET @@GLOBAL.GTID_PURGED=/*!80000 '+'*/ '$ids';`n" + $sql)
        Client 'mysql-8.4' 'kiln_gtid' 'DROP TABLE t;' | Out-Null
        Expect 'is back as of' (Kiln --json --confirmed db rollback mysql-8.4 $file.Name)
        Expect 'kept' (Client 'mysql-8.4' 'kiln_gtid' 'SELECT v FROM t;')
        # One that fails half way: the database is put back as it was.
        [IO.File]::WriteAllText($file.FullName, $sql + "`nTHIS IS NOT SQL;`n")
        Client 'mysql-8.4' 'kiln_gtid' 'UPDATE t SET v = ''newer'';' | Out-Null
        $failed = & $Kiln --json --confirmed db rollback mysql-8.4 $file.Name 2>&1 | Out-String
        $code = $LASTEXITCODE
        $global:LASTEXITCODE = 0
        if ($code -eq 0) { throw "a broken snapshot was rolled back:`n$failed" }
        Expect 'is as it was before' $failed
        Expect 'newer' (Client 'mysql-8.4' 'kiln_gtid' 'SELECT v FROM t;')
    } finally {
        & $Kiln --json --confirmed db drop mysql-8.4 kiln_gtid 2>&1 | Out-Null
        & $Kiln config save service:mysql-8.4 --from (Join-Path $work 'none.cnf') --yes 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
}
Check 'automatic snapshots (ADR 0086): before migrations and a drop, pruned to the limit, kept past it, none while off' {
    function Snaps($database) { @((JsonLines @(& $Kiln --json db snapshots mysql-8.4))[-1].data.snapshots | Where-Object { $_.database -eq $database }) }
    try {
        Kiln db snapshot-settings --keep 2 | Out-Null
        $s = (& $Kiln --json db snapshot-settings | Select-Object -Last 1 | ConvertFrom-Json).data
        if (-not $s.auto -or $s.daily -or $s.keep -ne 2) { throw "snapshot settings: $($s | ConvertTo-Json)" }
        foreach ($i in 1..3) {
            Expect 'Kept a snapshot of shop first (before-migrate)' (Kiln run shop artisan migrate --force)
            Start-Sleep -Milliseconds 1100   # one name per second
        }
        $auto = @(Snaps 'shop' | Where-Object { $_.kind -eq 'auto' -and $_.reason -eq 'before-migrate' })
        if ($auto.Length -ne 2) { throw "kept $($auto.Length) automatic snapshots, not 2: $($auto.file -join ', ')" }
        Expect "Kiln won't delete it" (Kiln db keep mysql-8.4 $auto[0].file)
        if (@(Snaps 'shop' | Where-Object { $_.kind -eq 'kept' }).Length -ne 1) { throw 'the kept snapshot is missing' }
        Expect 'is already kept' (Kiln db keep mysql-8.4 ((Snaps 'shop' | Where-Object { $_.kind -eq 'kept' })[0].file))
        # migrate:status changes nothing: no snapshot.
        if ((Kiln run shop artisan migrate:status) -match 'Kept a snapshot') { throw 'migrate:status took a snapshot' }
        # A drop keeps one first.
        Kiln db create mysql-8.4 kiln_dropme | Out-Null
        Expect 'before-drop' (& $Kiln --json --confirmed db drop mysql-8.4 kiln_dropme 2>&1 | Out-String)
        if (-not (Snaps 'kiln_dropme' | Where-Object { $_.reason -eq 'before-drop' })) { throw 'no snapshot before the drop' }
        # Off: none taken.
        Kiln db snapshot-settings --auto off | Out-Null
        if ((Kiln run shop artisan migrate --force) -match 'Kept a snapshot') { throw 'a snapshot was taken while off' }
    } finally {
        & $Kiln db snapshot-settings --auto on --keep 10 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
}
Check 'kiln queue (ADR 0107): what waits and what failed on a real app, run again, deleted only when asked, nothing it was given shown' {
    New-Item -ItemType Directory -Force (Join-Path $shop 'app\Jobs') | Out-Null
    Set-Content (Join-Path $shop 'app\Jobs\KilnFails.php') -Encoding ascii -Value @'
<?php

namespace App\Jobs;

class KilnFails implements \Illuminate\Contracts\Queue\ShouldQueue
{
    use \Illuminate\Foundation\Queue\Queueable;

    public $tries = 1;

    public function __construct(public string $given) {}

    public function handle(): void
    {
        throw new \RuntimeException('the printer is on fire');
    }
}
'@
    # What earlier checks left there.
    Kiln queue forget shop all --yes | Out-Null
    foreach ($n in 1, 2) { Kiln tinker shop "App\Jobs\KilnFails::dispatch('kiln-secret-$n')->onConnection('database');" | Out-Null }
    Kiln run shop artisan queue:work database --stop-when-empty | Out-Null
    $data = (& $Kiln --json queue show shop | Select-Object -Last 1 | ConvertFrom-Json).data
    if ($data.failed_total -ne 2 -or $data.failed[0].job -ne 'App\Jobs\KilnFails' -or $data.failed[0].error -notmatch 'printer is on fire') { throw "queue: $($data | ConvertTo-Json -Depth 5)" }
    if (($data | ConvertTo-Json -Depth 5) -match 'kiln-secret') { throw 'what a job was given is shown' }
    $id = $data.failed[0].id
    Expect 'KilnFails.php' (Kiln queue show shop $id)
    # Without a yes, nothing is deleted.
    & $Kiln --json queue forget shop $id | Out-Null
    $global:LASTEXITCODE = 0
    Expect '2 jobs failed' (Kiln queue show shop)
    Expect 'Deleted the failed job' (Kiln queue forget shop $id --yes)
    $out = & $Kiln queue retry shop $id 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -or $out -notmatch 'has no failed job') { throw "a job that is gone: $out" }
    $global:LASTEXITCODE = 0
    Expect 'Back on the queue: 1 job' (Kiln queue retry shop all)
    Expect 'No failed jobs' (Kiln queue show shop)
    Kiln run shop artisan queue:clear database --force | Out-Null
    Remove-Item (Join-Path $shop 'app\Jobs\KilnFails.php')
}
Check 'kiln tinker shop (ADR 0079): PHP run in the app with its PHP' {
    Expect '42' (Kiln tinker shop 'echo 6*7;')
}
Check 'a service without a dump tool says where its data is and what keeps it' {
    $out = (& $Kiln db dump redis-8.10 2>&1 | Out-String)
    Expect 'has no dump tool' $out
    Expect '--keep-data' $out
    $global:LASTEXITCODE = 0
}

Check 'servers.json follows the services: instances added after the tools are listed' {
    $servers = Get-Content "$env:LOCALAPPDATA\Kiln\tools\servers.json" -Raw | ConvertFrom-Json
    foreach ($name in 'mysql-8.4', 'redis-8.10', 'mongodb-9') {
        if ($servers.name -notcontains $name) { throw "$name missing from:`n$($servers | ConvertTo-Json -Compress)" }
    }
}
Check 'tool remove adminer: the site and its files go' {
    Kiln tool remove adminer | Out-Null
    if (Test-Path "$env:LOCALAPPDATA\Kiln\tools\adminer") { throw 'its folder is still there' }
    if ((Kiln sites) -match 'adminer\.test') { throw 'still a site' }
}

Check 'a server Kiln doesn''t run (ADR 0091): attached by port, its databases listed, made, dumped and snapshotted; never stopped by Kiln; detached' {
    # A MariaDB of its own, started by hand from Kiln's binaries: to Kiln, someone else's server.
    $bin = (Get-ChildItem "$env:LOCALAPPDATA\Kiln\services\bin\mariadb" -Directory | Select-Object -First 1).FullName
    $data = Join-Path $env:RUNNER_TEMP 'foreign-db'
    Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
    $init = & (Join-Path $bin 'bin\mariadb-install-db.exe') "--datadir=$data" 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "mariadb-install-db failed:`n$init" }
    $server = Start-Process (Join-Path $bin 'bin\mariadbd.exe') -PassThru -WindowStyle Hidden `
        -ArgumentList @('--no-defaults', "--datadir=`"$data`"", '--port=3399', '--bind-address=127.0.0.1')
    try {
        $deadline = (Get-Date).AddSeconds(60)
        do { Start-Sleep -Milliseconds 500; $up = Test-NetConnection 127.0.0.1 -Port 3399 -InformationLevel Quiet -WarningAction SilentlyContinue } until ($up -or (Get-Date) -gt $deadline)
        if (-not $up) { throw 'the hand-started MariaDB never answered on 3399' }
        Expect 'Attached foreign' (Kiln service attach mariadb --port 3399 --name foreign)
        $listed = (& $Kiln --json service list | Select-Object -Last 1 | ConvertFrom-Json).data.instances | Where-Object { $_.name -eq 'foreign' }
        if (-not $listed.external -or -not $listed.running) { throw "service list: $($listed | ConvertTo-Json -Depth 4)" }
        Kiln db create foreign kiln_foreign | Out-Null
        Expect 'kiln_foreign' (Kiln db list foreign)
        $dumpFile = Join-Path $env:RUNNER_TEMP 'foreign.sql'
        Remove-Item $dumpFile -ErrorAction SilentlyContinue
        Expect 'Wrote' (Kiln db dump foreign kiln_foreign --output $dumpFile)
        Expect 'Snapshot of kiln_foreign kept' (Kiln db snapshot foreign kiln_foreign)
        $refused = & $Kiln service stop foreign 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect "isn't run by Kiln" $refused
        if ($server.HasExited) { throw 'Kiln stopped the server it does not run' }
        # Copied into Kiln's (ADR 0097). MariaDB 12's own collation isn't MySQL's: refused before
        # anything is made. The rest goes to both, with a view of an account MySQL lacks.
        Expect 'on port 3399' (Kiln migrate scan)
        Client 'foreign' $null @'
CREATE DATABASE kiln_new CHARACTER SET utf8mb4 COLLATE utf8mb4_uca1400_ai_ci;
CREATE TABLE kiln_new.t (v VARCHAR(20));
ALTER DATABASE kiln_foreign CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
USE kiln_foreign;
CREATE TABLE t (id INT PRIMARY KEY, v VARCHAR(50), b BLOB) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
INSERT INTO t VALUES (1, 'it''s; (one)', 0x00FF1A), (2, NULL, '');
CREATE USER app@localhost;
CREATE DEFINER=app@localhost SQL SECURITY INVOKER VIEW named AS SELECT v FROM t WHERE v IS NOT NULL;
'@ | Out-Null
        foreach ($to in 'mariadb-11.8', 'mysql-8.4') {
            $out = Kiln migrate databases foreign $to kiln_foreign --as copied --yes
            Expect 'copied and verified: 1 table(s), 2 row(s)' $out
            Expect 'one' (Client $to 'copied' 'SELECT v FROM named;')
            $again = & $Kiln migrate databases foreign $to kiln_foreign --as copied --yes 2>&1 | Out-String
            $code = $LASTEXITCODE
            $global:LASTEXITCODE = 0
            if ($code -eq 0 -or $again -notmatch 'already has a database called copied') { throw "copied over a database: $again" }
        }
        foreach ($to in 'mariadb-11.8', 'mysql-8.4') { Client $to $null 'DROP DATABASE copied;' | Out-Null }
        # The same as the app does it (ADR 0099): found, previewed, copied as a job kilnd keeps.
        Kiln daemon start | Out-Null
        try {
            $found = (Kiln daemon call migrate.scan | ConvertFrom-Json).servers | Where-Object { $_.port -eq 3399 }
            if ($found.kind -ne 'mariadb' -or $found.attached -ne 'foreign') { throw "migrate.scan: $($found | ConvertTo-Json)" }
            # What the app chooses from: the databases of the server it doesn't run, and of Kiln's (I-192).
            $theirs = (Kiln daemon call services.databases '{\"name\":\"foreign\"}' | ConvertFrom-Json).databases
            if (@($theirs.name) -notcontains 'kiln_foreign') { throw "services.databases foreign: $($theirs | ConvertTo-Json)" }
            Kiln daemon call services.snapshots '{\"name\":\"foreign\"}' | Out-Null
            Kiln daemon call services.databases '{\"name\":\"mysql-8.4\"}' | Out-Null
            $words = '\"migrate\",\"databases\",\"foreign\",\"mysql-8.4\",\"--as\",\"kiln_foreign=from_app\",\"--\",\"kiln_foreign\",\"kiln_new\"'
            $id = ((Kiln daemon call jobs.start ('{\"args\":[' + $words + '],\"mode\":\"preview\"}')) | ConvertFrom-Json).job
            $job = WaitJob $id
            $states = @($job.finished.last.data.databases | ForEach-Object { "$($_.database) $($_.to) $($_.state)" }) -join '; '
            if (-not $job.finished.needs_confirmation -or $states -ne 'kiln_foreign from_app ready; kiln_new kiln_new blocked') { throw "the preview: $($job | ConvertTo-Json -Depth 8)" }
            if ((Kiln db list mysql-8.4) -match 'from_app') { throw 'a preview made the database' }
            $id = ((Kiln daemon call jobs.start ('{\"args\":[' + $words + '],\"mode\":\"apply\"}')) | ConvertFrom-Json).job
            WaitJob $id | Out-Null
            # Read again as a page opened later would: the job's list, then its lines and its end.
            $kept = (Kiln daemon call jobs.list | ConvertFrom-Json) | Where-Object { $_.job -eq $id }
            if ($kept.args[1] -ne 'databases' -or $kept.mode -ne 'apply') { throw "jobs.list: $($kept | ConvertTo-Json -Depth 5)" }
            $job = (Kiln daemon call jobs.get ('{\"job\":' + $id + '}')) | ConvertFrom-Json
            $states = @($job.finished.last.data.databases | ForEach-Object { "$($_.database) $($_.state)" }) -join '; '
            # One was named and refused, so it ends as an error, with every database's end all the same.
            if ($job.finished.ok -or $states -ne 'kiln_foreign verified; kiln_new skipped') { throw "the copy: $($job | ConvertTo-Json -Depth 8)" }
            $steps = @($job.events | Where-Object { $_.type -eq 'item' -and $_.item.database -eq 'kiln_foreign' } | ForEach-Object { $_.item.state }) -join ' '
            if ($steps -ne 'waiting reading loading checking verified') { throw "its states: $steps" }
            Expect 'one' (Client 'mysql-8.4' 'from_app' 'SELECT v FROM named;')
        } finally {
            & $Kiln daemon stop 2>&1 | Out-Null
            $global:LASTEXITCODE = 0
            Client 'mysql-8.4' $null 'DROP DATABASE IF EXISTS from_app;' | Out-Null
        }
        $lacks = & $Kiln migrate databases foreign mysql-8.4 kiln_new --yes 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect 'uses the collation utf8mb4_uca1400_ai_ci' $lacks
        $wrong = & $Kiln service attach mariadb --port 3399 --name wrong --user nobody --password nope 2>&1 | Out-String
        $global:LASTEXITCODE = 0
        Expect "couldn't log in" $wrong
        Expect 'Detached foreign' (Kiln service detach foreign)
        if ($server.HasExited) { throw 'detach stopped the server' }
    } finally {
        & $Kiln service detach foreign 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
        Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 2
        Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
        # Kiln's own folder for it (its snapshot), which detach keeps.
        Remove-Item -Recurse -Force "$env:LOCALAPPDATA\Kiln\services\foreign" -ErrorAction SilentlyContinue
    }
}
Check 'kiln migrate databases (ADR 0097): PostgreSQL 17 to 18, checked; 18 to 17 refused' {
    Client 'postgres-17' 'kiln_ci' @'
CREATE TABLE people (id BIGSERIAL PRIMARY KEY, name TEXT, doc JSONB, raw BYTEA);
INSERT INTO people (name, doc, raw) VALUES (E'tab\there\\', '{"a": 1}', '\x00ff'), (NULL, NULL, ''), ('last ', '[]', NULL);
CREATE VIEW named AS SELECT name FROM people WHERE name IS NOT NULL;
CREATE FUNCTION one() RETURNS int LANGUAGE sql AS 'SELECT 1';
'@ | Out-Null
    $out = Kiln migrate databases postgres-17 postgres-18 kiln_ci --as moved --yes
    Expect 'copied and verified: 2 table(s)' $out
    Client 'postgres-18' 'moved' "INSERT INTO people (name) VALUES ('new');" | Out-Null
    Expect '4' (Client 'postgres-18' 'moved' 'SELECT MAX(id) FROM people;')
    Client 'postgres-18' 'postgres' 'DROP DATABASE moved;' | Out-Null
    $back = & $Kiln migrate databases postgres-18 postgres-17 --yes 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    # The start of it: PowerShell breaks a program's error lines at the window's width.
    Expect 'PostgreSQL 17 is older than PostgreSQL 18' $back
}
Check 'kiln service updates (ADR 0090): every instance on Kiln''s pin; update and rollback say why they do nothing' {
    Expect 'Every service is on the patch Kiln pins' (Kiln service updates)
    $list = (& $Kiln --json service updates | Select-Object -Last 1 | ConvertFrom-Json).data.instances
    if (-not ($list | Where-Object { $_.name -eq 'mysql-8.4' -and -not $_.newer })) { throw "service updates: $($list | ConvertTo-Json -Depth 4)" }
    Expect 'already on' (Kiln service update mysql-8.4 --yes)
    Expect 'Every service is on the patch Kiln pins' (Kiln service update --all --yes)
    $refused = & $Kiln service rollback mysql-8.4 --yes 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    Expect 'no earlier version' $refused
}
Check 'kiln config (ADR 0089): .env and php.ini checked before saving, backed up, restored; MySQL takes a setting and refuses a bad one' {
    $work = Join-Path $env:RUNNER_TEMP 'kiln-config'
    New-Item -ItemType Directory -Force $work | Out-Null
    # .env: saved with a backup, a broken one refused, the backup restored byte for byte.
    $before = (Get-FileHash $envFile -Algorithm SHA256).Hash
    $text = (& $Kiln --json config show env:shop | Select-Object -Last 1 | ConvertFrom-Json).data.text
    [System.IO.File]::WriteAllText((Join-Path $work 'env.txt'), $text + "KILN_CONFIG_TEST=1`n")
    Expect 'Saved .env of shop' (Kiln config save env:shop --from (Join-Path $work 'env.txt') --yes)
    if ((Get-Content $envFile -Raw) -notmatch 'KILN_CONFIG_TEST=1') { throw 'the .env was not saved' }
    [System.IO.File]::WriteAllText((Join-Path $work 'bad.txt'), $text + "this is not a setting`n")
    $refused = & $Kiln config save env:shop --from (Join-Path $work 'bad.txt') --yes 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    if ($refused -notmatch 'not KEY=value') { throw "a broken .env was saved:`n$refused" }
    $backup = @((& $Kiln --json config backups env:shop | Select-Object -Last 1 | ConvertFrom-Json).data.backups)[0]
    Kiln config restore env:shop $backup --yes | Out-Null
    if ((Get-FileHash $envFile -Algorithm SHA256).Hash -ne $before) { throw 'restore did not put the .env back byte for byte' }

    # php.ini: a line PHP can't start with is refused, nothing written; a good one is saved
    # (its workers restart) and put back.
    $php = 'php:' + ((& $Kiln --json php list | Select-Object -Last 1 | ConvertFrom-Json).data.versions | Select-Object -First 1).version
    $ini = (& $Kiln --json config show $php | Select-Object -Last 1 | ConvertFrom-Json).data
    [System.IO.File]::WriteAllText((Join-Path $work 'php.ini'), $ini.text + "`nextension=kiln_no_such_extension`n")
    $refused = & $Kiln config save $php --from (Join-Path $work 'php.ini') --yes 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    if ($refused -notmatch "doesn't start cleanly") { throw "a broken php.ini was saved:`n$refused" }
    if ((Get-Content $ini.path -Raw) -match 'kiln_no_such_extension') { throw 'the broken php.ini was written' }
    $iniBefore = (Get-FileHash $ini.path -Algorithm SHA256).Hash
    [System.IO.File]::WriteAllText((Join-Path $work 'php.ini'), $ini.text + "`n; kiln-config-test`n")
    Expect 'Saved php.ini' (Kiln config save $php --from (Join-Path $work 'php.ini') --yes)
    ShopPage
    $iniBackup = @((& $Kiln --json config backups $php | Select-Object -Last 1 | ConvertFrom-Json).data.backups)[0]
    Kiln config restore $php $iniBackup --yes | Out-Null
    if ((Get-FileHash $ini.path -Algorithm SHA256).Hash -ne $iniBefore) { throw 'php.ini is not back byte for byte' }

    # MySQL's own settings: a value it takes, then an option it can't start with (back to the last good file).
    $cnf = (& $Kiln --json config show service:mysql-8.4 | Select-Object -Last 1 | ConvertFrom-Json).data
    if ($cnf.path -notmatch 'custom\.cnf$') { throw "mysql's settings file: $($cnf.path)" }
    [System.IO.File]::WriteAllText((Join-Path $work 'my.cnf'), "[mysqld]`nmax_connections=321`n")
    Expect 'Saved' (Kiln config save service:mysql-8.4 --from (Join-Path $work 'my.cnf') --yes)
    $max = Client 'mysql-8.4' 'shop' 'SELECT @@max_connections;'
    if ($max -notmatch '321') { throw "max_connections after the save:`n$max" }
    [System.IO.File]::WriteAllText((Join-Path $work 'bad.cnf'), "[mysqld]`nkiln-no-such-option=1`n")
    $refused = & $Kiln config save service:mysql-8.4 --from (Join-Path $work 'bad.cnf') --yes 2>&1 | Out-String
    $global:LASTEXITCODE = 0
    if ($refused -notmatch "didn't start with the new settings") { throw "a bad option was kept:`n$refused" }
    if ((Get-Content $cnf.path -Raw) -notmatch 'max_connections=321') { throw 'the last good settings did not come back' }
    if ((Client 'mysql-8.4' 'shop' 'SELECT 1;') -notmatch '1') { throw 'mysql-8.4 is not answering after the rollback' }
    # Back to an empty file of settings.
    [System.IO.File]::WriteAllText((Join-Path $work 'my.cnf'), "[mysqld]`n")
    Kiln config save service:mysql-8.4 --from (Join-Path $work 'my.cnf') --yes | Out-Null
}
Check 'notifications (ADR 0087): kilnd tells of mail Mailpit caught and of a long job done, keeps them, clears them' {
    function Notices { @((Kiln daemon call notifications.list | ConvertFrom-Json).notifications) }
    # The daemon was stopped earlier: started for this check, after which its notifier's first look
    # (a few seconds) sets the count the new mail is told against.
    Kiln daemon start | Out-Null
    try {
    Start-Sleep -Seconds 8
    Send-MailMessage -SmtpServer 127.0.0.1 -Port $script:smtp -From app@example.test -To you@example.test `
        -Subject 'kiln-notify-test' -Body 'hello' -WarningAction SilentlyContinue
    $deadline = (Get-Date).AddSeconds(40)
    while (-not (Notices | Where-Object { $_.kind -eq 'mail' -and $_.title -eq 'Mail caught: kiln-notify-test' }) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    $mail = Notices | Where-Object { $_.title -eq 'Mail caught: kiln-notify-test' }
    if (-not $mail) { throw "no mail notification: $((Notices) | ConvertTo-Json -Depth 4)" }
    if ($mail.body -notmatch 'From app@example\.test to you@example\.test') { throw "the mail notification says: $($mail.body)" }
    # A job of 20 seconds or more is told when it ends.
    $id = ((Kiln daemon call jobs.start '{\"args\":[\"run\",\"shop\",\"artisan\",\"tinker\",\"--execute\",\"sleep(21);\"],\"mode\":\"apply\"}') | ConvertFrom-Json).job
    $job = WaitJob $id
    if (-not $job.finished.ok) { throw "the long job failed: $($job.finished | ConvertTo-Json -Depth 5)" }
    if (-not (Notices | Where-Object { $_.kind -eq 'job' -and $_.title -match '^Done: kiln run shop artisan tinker' })) { throw "no job notification: $((Notices) | ConvertTo-Json -Depth 4)" }
    # Kept in kilnd's state folder, and cleared on request.
    if (-not (Test-Path "$env:APPDATA\Kiln\notifications.json") -and -not (Get-ChildItem "$env:APPDATA\Kiln" -Recurse -Filter notifications.json -ErrorAction SilentlyContinue)) { throw 'notifications.json not written' }
    Kiln daemon call notifications.clear | Out-Null
    if ((Notices).Length -ne 0) { throw 'notifications.clear left some' }
    } finally {
        & $Kiln daemon stop 2>&1 | Out-Null
        $global:LASTEXITCODE = 0
    }
}
}

Say '== uninstall'
Save-Downloads
if (Runs 'databases') {
Check 'kiln uninstall refuses while services hold data, and changes nothing' {
    $out = (& $Kiln uninstall --yes 2>&1 | ForEach-Object { "$_" }) -join "`n"
    if ($LASTEXITCODE -eq 0) { throw "uninstall went ahead without --delete-data:`n$out" }
    Expect 'hold data' $out
    Expect 'kiln uninstall --keep-data' $out
    if (-not (Test-Path "$env:LOCALAPPDATA\Kiln")) { throw 'Kiln folders were touched' }
    $global:LASTEXITCODE = 0
}
Check '--keep-data and --delete-data can''t be given together' {
    $out = (& $Kiln uninstall --yes --keep-data --delete-data 2>&1 | Out-String)
    if ($LASTEXITCODE -eq 0) { throw "both were taken:`n$out" }
    $global:LASTEXITCODE = 0
}
}
$script:kept = ''
# Both ways to uninstall (P3-12), each in a group: they must leave the machine as it was, apart from the
# kept data folder.
if (Runs 'databases') {
    Check 'kiln uninstall --delete-data: the services'' data deleted with Kiln' {
        $out = Kiln uninstall --yes --delete-data
        $out -split "`n" | ForEach-Object { Say "     $_" }
        if ($out -match 'Copied the services') { throw 'it kept data without --keep-data' }
    }
} elseif (Runs 'sites') {
    # A change to Windows, for this way to uninstall to take out too.
    SetUp 'names answered by Kiln' { Kiln dns on --yes; Kiln daemon stop }
Check 'kiln uninstall --keep-data: the services'' data copied to the home folder first' {
    $out = Kiln uninstall --yes --keep-data
    $out -split "`n" | ForEach-Object { Say "     $_" }
    $script:kept = [regex]::Match($out, 'Copied the services'' data to (.+)\.').Groups[1].Value.Trim()
    if (-not $script:kept -or -not (Test-Path $script:kept)) { throw "no kept folder in:`n$out" }
    foreach ($instance in 'mysql-8.4', 'postgres-18', 'mailpit-1', 'redis-8.10') {
        if (-not (Get-ChildItem (Join-Path $script:kept $instance) -Recurse -File -ErrorAction SilentlyContinue)) {
            throw "$instance's data isn't in $($script:kept)"
        }
    }
    if (-not (Get-ChildItem (Join-Path $script:kept 'mysql-8.4\shop') -ErrorAction SilentlyContinue)) {
        throw 'the shop database isn''t in the kept MySQL data'
    }
    $was = Get-Content (Join-Path $script:kept 'kiln-services.json') -Raw | ConvertFrom-Json
    if ($was.'mysql-8.4'.kind -ne 'mysql' -or $was.'mailpit-1'.version -notmatch '^\d') { throw "the list of what was kept: $($was | ConvertTo-Json)" }
} } else {
    # Not a check of its own: this group's part is that Kiln's DNS rule goes too, in the comparison below.
    SetUp 'the end, without Kiln' { (Kiln uninstall --yes --delete-data) -split "`n" | ForEach-Object { Say "     $_" } }
}
# The kept data is the one thing uninstall leaves; the test removes it before comparing.
if ($script:kept) { Remove-Item $script:kept -Recurse -Force -ErrorAction SilentlyContinue }
if (Runs 'sites') {
Check 'uninstall left the project''s .env as it was: still pointed at MySQL' {
    if ((Get-Content $envFile -Raw) -notmatch '(?m)^DB_CONNECTION=mysql') { throw 'the .env was changed' }
}
}
Start-Sleep -Seconds 2
& (Join-Path $vm 'snapshot.ps1') | Set-Content (Join-Path $dir 'after.txt') -Encoding utf8
Compare-Snapshot 'after.txt' 'after uninstall'
if (Test-Path "$env:LOCALAPPDATA\Kiln") {
    Get-ChildItem "$env:LOCALAPPDATA\Kiln" -Recurse -Force | Select-Object -First 20 | ForEach-Object { Say "     left: $($_.FullName)" }
}

Say $(if ($script:failed) { '== FAILED' } else { '== PASSED' })
exit $(if ($script:failed) { 1 } else { 0 })
