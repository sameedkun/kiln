# A Laravel project for the exit run's by-hand part (P4-14): one page that queues a job, dumps,
# logs and mails, shows what came of it, and lists the Stripe events it was sent. It has its
# own folder and database; no other project is touched.
#
#   powershell -ExecutionPolicy Bypass -File tests\manual\exit-check.ps1 -Folder D:\Code\Laravel
#   powershell -ExecutionPolicy Bypass -File tests\manual\exit-check.ps1 -Folder D:\Code\Laravel -Remove
#
# Run it in a normal terminal, with the installed Kiln running and a MySQL service in it.
param(
    [string] $Folder = (Get-Location).Path,
    [string] $Name = 'kiln-check',
    [switch] $Remove
)
$ErrorActionPreference = 'Stop'
$project = Join-Path $Folder $Name
$marker = Join-Path $project 'kiln-check.marker'
function Kiln {
    $ErrorActionPreference = 'Continue'
    & kiln.exe @args
    if ($LASTEXITCODE) { throw "kiln $args failed ($LASTEXITCODE)" }
}
function Setting($key) { [regex]::Match((Get-Content (Join-Path $project '.env') -Raw), "(?m)^$key=`"?([^`"\r\n]*)").Groups[1].Value }
function Instances { (& kiln.exe --json service list | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object type -eq 'result').data.instances }

if ($Remove) {
    if (-not (Test-Path $marker)) { throw "$project wasn't made by this script; nothing was removed" }
    $database = Setting 'DB_DATABASE'
    $port = Setting 'DB_PORT'
    $all = Instances
    $all | Where-Object { $_.project -eq $project } | ForEach-Object { Kiln service remove $_.name --delete-data }
    $mysql = $all | Where-Object { $_.kind -eq 'mysql' -and "$($_.main_port)" -eq $port } | Select-Object -First 1
    if ($mysql -and $database) { Kiln --json --confirmed db drop $mysql.name $database }
    Kiln unlink $Name
    Remove-Item -Recurse -Force $project
    "Removed $project and its database."
    return
}

if (Test-Path $project) { throw "$project is already there" }
Kiln new $Name --path $Folder --secure --db mysql
Set-Content $marker 'Made by tests/manual/exit-check.ps1; -Remove deletes this folder.' -Encoding ascii

# Files Laravel reads: UTF-8 without a byte order mark.
function Save($path, $text) {
    $file = Join-Path $project $path
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    [IO.File]::WriteAllText($file, $text, (New-Object Text.UTF8Encoding $false))
}

Save 'app\Jobs\KilnCheck.php' @'
<?php

namespace App\Jobs;

use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Log;

class KilnCheck implements ShouldQueue
{
    use Queueable;

    public function __construct(public string $queuedAt) {}

    public function handle(): void
    {
        Cache::forever('kiln.job', ['queued' => $this->queuedAt, 'ran' => now()->toTimeString(), 'pid' => getmypid()]);
        Log::info("Kiln check: the job queued at {$this->queuedAt} ran on the worker.");
    }
}
'@

Save 'routes\web.php' @'
<?php

use App\Jobs\KilnCheck;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Mail;
use Illuminate\Support\Facades\Route;

$state = fn () => [
    'php' => PHP_VERSION,
    'laravel' => app()->version(),
    'database' => config('database.default').' / '.DB::connection()->getDatabaseName(),
    'queue' => config('queue.default'),
    'waiting' => app('queue')->size(),
    'job' => Cache::get('kiln.job'),
    'stripe_key' => (bool) env('STRIPE_SECRET'),
    'stripe' => Cache::get('kiln.stripe', []),
];

Route::get('/', fn () => view('kiln-check', ['state' => $state()]));
Route::get('/state', $state);

Route::post('/job', function () {
    KilnCheck::dispatch(now()->toTimeString());

    return back()->with('done', 'Queued a job. The worker should run it within a few seconds.');
});

Route::post('/dump', function () {
    dump('Kiln check: a dump', ['at' => now()->toTimeString(), 'numbers' => [1, 2, 3]]);

    return back()->with('done', "Called dump(). It should be in the site's Dumps tab, not on a page.");
});

Route::post('/log', function () {
    Log::warning('Kiln check: a log line written at '.now()->toTimeString());

    return back()->with('done', 'Wrote a line to laravel.log. Logs should show it without a reload.');
});

Route::post('/mail', function () {
    Mail::raw('Sent by the Kiln check page.', fn ($m) => $m->to('you@example.test')->subject('Kiln check '.now()->toTimeString()));

    return back()->with('done', 'Sent a mail. It should be at https://mailpit.test.');
});

// Where Kiln's Stripe process forwards events. Not signature-checked: this only shows arrival.
Route::post('/stripe/webhook', function (Request $request) {
    $event = ['type' => $request->input('type'), 'at' => now()->toTimeString()];
    Cache::forever('kiln.stripe', array_slice([$event, ...Cache::get('kiln.stripe', [])], 0, 10));

    return ['received' => true];
})->withoutMiddleware('web');
'@

Save 'resources\views\kiln-check.blade.php' @'
<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Kiln check</title>
<style>
  :root { color-scheme: light dark; }
  body { font: 15px/1.5 system-ui, sans-serif; max-width: 720px; margin: 48px auto; padding: 0 20px; }
  h1 { font-size: 22px; margin: 0 0 4px; }
  p { margin: 0 0 20px; }
  form { display: inline; }
  button { font: inherit; padding: 8px 14px; margin: 0 6px 8px 0; cursor: pointer; }
  .done { border-left: 3px solid #e8590c; padding: 6px 12px; }
  table { width: 100%; border-collapse: collapse; margin-top: 16px; }
  th, td { text-align: left; padding: 9px 0; border-bottom: 1px solid #8884; vertical-align: top; }
  th { width: 170px; font-weight: 600; }
</style>
</head>
<body>
<h1>Kiln check</h1>
<p>PHP {{ $state['php'] }}, Laravel {{ $state['laravel'] }}, {{ $state['database'] }}</p>
@if (session('done'))
  <p class="done" role="status">{{ session('done') }}</p>
@endif
@foreach (['job' => 'Queue a job', 'dump' => 'Call dump()', 'log' => 'Write a log line', 'mail' => 'Send a mail'] as $path => $label)
  <form method="post" action="/{{ $path }}">@csrf<button>{{ $label }}</button></form>
@endforeach
<table>
  <tr><th>Jobs waiting</th><td id="waiting"></td></tr>
  <tr><th>Last job</th><td id="job"></td></tr>
  <tr><th>Stripe key in .env</th><td id="key"></td></tr>
  <tr><th>Stripe events</th><td id="stripe"></td></tr>
</table>
<script>
  const put = (id, text) => (document.getElementById(id).textContent = text);
  const show = (s) => {
    put('waiting', `${s.waiting} (${s.queue} queue)`);
    put('job', s.job ? `queued ${s.job.queued}, ran ${s.job.ran} in process ${s.job.pid}` : 'none has run yet');
    put('key', s.stripe_key ? 'yes' : 'no (add STRIPE_SECRET to test Stripe)');
    put('stripe', s.stripe.length ? s.stripe.map((e) => `${e.type} at ${e.at}`).join(', ') : 'none yet');
  };
  show(@json($state));
  setInterval(() => fetch('/state').then((r) => r.json()).then(show).catch(() => {}), 2000);
</script>
</body>
</html>
'@

$url = "https://$Name.test"
Kiln service add queue --project $project
Kiln service add dumps --project $project
$dumps = (Instances | Where-Object { $_.kind -eq 'dumps' -and $_.project -eq $project }).name
Kiln env use $dumps --yes
$mailpit = (Instances | Where-Object { $_.kind -eq 'mailpit' } | Select-Object -First 1).name
if ($mailpit) { Kiln env use $mailpit --project $project --yes }
"Ready: $url"
