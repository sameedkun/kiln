<?php

// Kiln's recorder (ADR 0105): what a Laravel request does, for `kiln queries` and the app's Queries
// tab. PHP loads it before the site's own code, only in the workers of sites being recorded.
//
// Nothing in here may change what the site does: it adds no output, catches its own failures, and
// leaves out what a query was given (the values for its ?), as they can be anyone's data.

(static function (): void {
    try {
        $folder = get_cfg_var('kiln.record');
        $root = rtrim(str_replace('\\', '/', $_SERVER['DOCUMENT_ROOT'] ?? ''), '/');
        $script = str_replace('\\', '/', $_SERVER['SCRIPT_FILENAME'] ?? '');
        $project = dirname($root);
        $host = strtolower($_SERVER['SERVER_NAME'] ?? '');
        if (! $folder || strcasecmp($script, "$root/index.php") !== 0
            || ! is_file("$project/artisan") || ! is_file("$project/vendor/autoload.php")
            || ! preg_match('/^[a-z0-9][a-z0-9-]*(\.[a-z0-9-]+)*\.[a-z][a-z0-9-]*$/', $host)) {
            return;
        }

        $seen = new stdClass();
        $seen->queries = [];
        $seen->more = 0;
        $seen->sql_ms = 0.0;
        $seen->count = 0;
        $seen->http = [];
        $seen->jobs = [];
        $seen->cache = ['hits' => 0, 'misses' => 0];
        $seen->error = null;
        $seen->app = null;

        // The first line of the project's own code that led here, not the framework's.
        $caller = static function () use ($project): ?array {
            foreach (debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS, 80) as $frame) {
                $file = str_replace('\\', '/', $frame['file'] ?? '');
                if ($file !== '' && stripos($file, "$project/") === 0
                    && stripos($file, "$project/vendor/") !== 0
                    && strcasecmp($file, "$project/public/index.php") !== 0
                    && strcasecmp($file, "$project/artisan") !== 0) {
                    return [substr($file, strlen($project) + 1), $frame['line'] ?? 0];
                }
            }

            return null;
        };

        $listen = static function () use ($seen, $caller): void {
            $app = \Illuminate\Container\Container::getInstance();
            if (! $app->bound('events')) {
                return;
            }
            $seen->app = $app;
            // A listener's failure is Kiln's, never the site's.
            $on = static function (string $event, Closure $do) use ($app): void {
                $app['events']->listen($event, static function ($e) use ($do): void {
                    try {
                        $do($e);
                    } catch (\Throwable) {
                    }
                });
            };
            $on('Illuminate\Database\Events\QueryExecuted', static function ($e) use ($seen, $caller): void {
                $seen->count++;
                $seen->sql_ms += (float) $e->time;
                if (count($seen->queries) >= 1000) {
                    $seen->more++;

                    return;
                }
                $seen->queries[] = [
                    'sql' => mb_strcut((string) $e->sql, 0, 4000),
                    'ms' => round((float) $e->time, 2),
                    'on' => (string) $e->connectionName,
                    'from' => $caller(),
                ];
            });
            $on('Illuminate\Http\Client\Events\ResponseReceived', static function ($e) use ($seen, $caller): void {
                if (count($seen->http) < 100) {
                    $seen->http[] = [
                        'method' => $e->request->method(),
                        // Without its query: a key is often in it.
                        'url' => mb_strcut(preg_replace('~[?#].*$|(?<=//)[^/@]*@~', '', $e->request->url()), 0, 500),
                        'status' => $e->response->status(),
                        'ms' => isset($e->response->transferStats) ? round($e->response->transferStats->getTransferTime() * 1000, 1) : null,
                        'from' => $caller(),
                    ];
                }
            });
            $on('Illuminate\Cache\Events\CacheHit', static function () use ($seen): void {
                $seen->cache['hits']++;
            });
            $on('Illuminate\Cache\Events\CacheMissed', static function () use ($seen): void {
                $seen->cache['misses']++;
            });
            $on('Illuminate\Queue\Events\JobQueued', static function ($e) use ($seen): void {
                if (count($seen->jobs) < 100) {
                    $seen->jobs[] = is_object($e->job) ? get_class($e->job) : mb_strcut((string) $e->job, 0, 200);
                }
            });
            $on('Illuminate\Log\Events\MessageLogged', static function ($e) use ($seen): void {
                $error = $e->context['exception'] ?? null;
                if ($error instanceof \Throwable) {
                    $seen->error = get_class($error);
                }
            });
        };

        // A compiled Blade view names the file it came from at its end.
        $source = static function (?array $from) use ($project): ?array {
            static $views = [];
            if ($from === null || ! str_starts_with($from[0], 'storage/framework/views/')) {
                return $from;
            }
            $views[$from[0]] ??= preg_match(
                '~/\*\*PATH (.+?) ENDPATH\*\*/~',
                (string) @file_get_contents("$project/{$from[0]}", false, null, max(0, (int) @filesize("$project/{$from[0]}") - 1500)),
                $found
            ) ? str_replace('\\', '/', $found[1]) : $from[0];
            $view = $views[$from[0]];
            // Its lines aren't the view's, so none is given.
            return [stripos($view, "$project/") === 0 ? substr($view, strlen($project) + 1) : $view, 0];
        };

        register_shutdown_function(static function () use ($seen, $folder, $host, $source): void {
            try {
                if ($seen->app === null) {
                    return;
                }
                $route = null;
                try {
                    $route = $seen->app['router']->current();
                } catch (\Throwable) {
                }
                foreach (['queries', 'http'] as $list) {
                    foreach ($seen->$list as &$entry) {
                        $entry['from'] = $source($entry['from']);
                    }
                    unset($entry);
                }
                $began = (float) ($_SERVER['REQUEST_TIME_FLOAT'] ?? microtime(true));
                $line = json_encode([
                    'id' => bin2hex(random_bytes(6)),
                    'at' => round($began, 3),
                    'method' => $_SERVER['REQUEST_METHOD'] ?? '',
                    'uri' => mb_strcut($_SERVER['REQUEST_URI'] ?? '', 0, 1000),
                    'route' => $route?->uri(),
                    'action' => $route?->getActionName(),
                    'status' => http_response_code() ?: 200,
                    'ms' => round((microtime(true) - $began) * 1000, 1),
                    'memory' => memory_get_peak_usage(true),
                    'count' => $seen->count,
                    'sql_ms' => round($seen->sql_ms, 2),
                    'more' => $seen->more,
                    'queries' => $seen->queries,
                    'http' => $seen->http,
                    'cache' => $seen->cache,
                    'jobs' => $seen->jobs,
                    'error' => $seen->error,
                ], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE);
                if ($line === false) {
                    return;
                }
                $file = "$folder/$host.jsonl";
                // One older file is kept; another worker writing just now keeps this from working, and
                // the next request tries again.
                if ((int) @filesize($file) > 8 * 1024 * 1024) {
                    @rename($file, "$file.1");
                }
                @file_put_contents($file, "$line\n", FILE_APPEND | LOCK_EX);
            } catch (\Throwable) {
            }
        });

        // Composer puts its loader before those that are there, so it is loaded first: the site's own
        // `require` of it then gets the same one back. Laravel asks for BootProviders once every provider
        // is registered and before any has started, which is the moment to listen.
        require_once "$project/vendor/autoload.php";
        $wait = static function (string $class) use (&$wait, $listen): void {
            if ($class === 'Illuminate\Foundation\Bootstrap\BootProviders') {
                spl_autoload_unregister($wait);
                try {
                    $listen();
                } catch (\Throwable) {
                }
            }
        };
        spl_autoload_register($wait, true, true);
    } catch (\Throwable) {
    }
})();

// The file php.ini itself names, which this one took the place of.
if ($kilnThen = get_cfg_var('kiln.prepend')) {
    require $kilnThen;
}
unset($kilnThen);
