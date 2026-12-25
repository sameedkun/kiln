<?php

// Kiln's recorder (ADR 0105): what a Laravel request does, for `kiln queries` and the app's Queries
// tab. PHP loads it before the site's own code, only in the workers of sites being recorded.
//
// Nothing in here may change what the site does: it adds no output, catches its own failures, and
// leaves out what a query or an address was given, as that can be anyone's data. It is written for
// PHP 7.4, the oldest Kiln installs.

(static function () {
    try {
        // The site's name as Kiln has it, from its own web server: a visitor chooses the Host.
        $host = $_SERVER['KILN_SITE'] ?? '';
        unset($_SERVER['KILN_SITE'], $_ENV['KILN_SITE']);
        $folder = get_cfg_var('kiln.record');
        $root = rtrim(str_replace('\\', '/', $_SERVER['DOCUMENT_ROOT'] ?? ''), '/');
        $script = str_replace('\\', '/', $_SERVER['SCRIPT_FILENAME'] ?? '');
        $project = dirname($root);
        if (! $folder || strcasecmp($script, "$root/index.php") !== 0
            || ! is_file("$project/artisan") || ! is_file("$project/vendor/autoload.php")
            || ! preg_match('/^[a-z0-9][a-z0-9-]*(\.[a-z0-9-]+)+$/D', $host)) {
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

        // An address without what may be a secret in it: a query's values, and parts that look like a
        // key. Of another server's, only the parts that are plainly words or versions are kept.
        $address = static function (string $uri, bool $theirs): string {
            $uri = explode('#', $uri, 2)[0];
            [$path, $query] = array_pad(explode('?', $uri, 2), 2, null);
            $from = $theirs && preg_match('~^[a-z]+://[^/]*~i', $path, $m) ? $m[0] : '';
            $parts = explode('/', substr($path, strlen($from)));
            foreach ($parts as $i => $part) {
                $hidden = $theirs
                    ? ! preg_match('~^([A-Z]?[a-z][a-z_.-]{0,39}|v?\d{1,12}([.-]\d{1,4})*)?$~D', $part)
                    : preg_match('~(?=[A-Za-z_]*\d)(?=[\d_]*[A-Za-z])[A-Za-z0-9_]{20,}~', $part);
                if ($hidden) {
                    $parts[$i] = '…';
                }
            }
            $kept = preg_replace('~//[^/@]*@~', '//', $from) . implode('/', $parts);
            if ($query !== null && $query !== '' && ! $theirs) {
                $names = [];
                foreach (explode('&', $query) as $given) {
                    [$name, $value] = array_pad(explode('=', $given, 2), 2, null);
                    // Without a value, the name may be the secret.
                    $names[] = $value === null || strlen($name) > 40 ? '…' : "$name=…";
                }
                $kept .= '?' . implode('&', array_slice($names, 0, 20));
            }

            return substr($kept, 0, 1000);
        };

        // A query without the text written straight into it. MySQL takes "…" for text too; elsewhere it is
        // a name.
        $plain = static function (string $sql, string $driver): string {
            $text = in_array($driver, ['mysql', 'mariadb'], true) ? '~([\'"])(?:(?!\1)[^\\\\]|\\\\.|\1\1)*+(?:\1|\\\\?$)~s' : "~(')(?:[^']|'')*+(?:'|$)~";

            return preg_replace($text, "'…'", substr($sql, 0, 4000)) ?? '(a query Kiln can\'t show)';
        };

        $write = null;
        $listen = static function () use ($seen, $caller, $address, $plain, &$write): void {
            $app = \Illuminate\Container\Container::getInstance();
            if (! $app->bound('events')) {
                return;
            }
            $seen->app = $app;
            // Not before now: Laravel has registered its own by here, and has to see a fatal error
            // before anything else runs.
            register_shutdown_function($write);
            // A listener's failure is Kiln's, never the site's.
            $on = static function (string $event, Closure $do) use ($app): void {
                $app['events']->listen($event, static function ($e) use ($do): void {
                    try {
                        $do($e);
                    } catch (\Throwable $ignored) {
                    }
                });
            };
            $on('Illuminate\Database\Events\QueryExecuted', static function ($e) use ($seen, $caller, $plain): void {
                $seen->count++;
                $seen->sql_ms += (float) $e->time;
                if (count($seen->queries) >= 1000) {
                    $seen->more++;

                    return;
                }
                $seen->queries[] = [
                    'sql' => $plain((string) $e->sql, $e->connection->getDriverName()),
                    'ms' => round((float) $e->time, 2),
                    'on' => (string) $e->connectionName,
                    'from' => $caller(),
                ];
            });
            $on('Illuminate\Http\Client\Events\ResponseReceived', static function ($e) use ($seen, $caller, $address): void {
                if (count($seen->http) < 100) {
                    $seen->http[] = [
                        'method' => $e->request->method(),
                        'url' => $address((string) $e->request->url(), true),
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
                    $seen->jobs[] = is_object($e->job) ? get_class($e->job) : substr((string) $e->job, 0, 200);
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
            if ($from === null || strpos($from[0], 'storage/framework/views/') !== 0) {
                return $from;
            }
            if (! isset($views[$from[0]])) {
                $compiled = "$project/{$from[0]}";
                $end = is_file($compiled) ? (string) file_get_contents($compiled, false, null, max(0, (int) filesize($compiled) - 1500)) : '';
                $views[$from[0]] = preg_match('~/\*\*PATH (.+?) ENDPATH\*\*/~', $end, $found)
                    ? str_replace('\\', '/', $found[1]) : $from[0];
            }
            $view = $views[$from[0]];
            // Its lines aren't the view's, so none is given.
            return [stripos($view, "$project/") === 0 ? substr($view, strlen($project) + 1) : $view, 0];
        };

        $write = static function () use ($seen, $folder, $host, $source, $address): void {
            try {
                // After a page that ran out of memory there is none left for this.
                if ((error_get_last()['type'] ?? 0) === E_ERROR) {
                    ini_set('memory_limit', '-1');
                }
                if (! is_dir($folder)) {
                    return;
                }
                $route = null;
                try {
                    $route = $seen->app['router']->current();
                } catch (\Throwable $ignored) {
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
                    'uri' => $address((string) ($_SERVER['REQUEST_URI'] ?? ''), false),
                    'route' => $route ? $route->uri() : null,
                    'action' => $route ? $route->getActionName() : null,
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
                if (is_file($file) && (int) @filesize($file) > 8 * 1024 * 1024) {
                    @rename($file, "$file.1");
                }
                @file_put_contents($file, "$line\n", FILE_APPEND | LOCK_EX);
            } catch (\Throwable $ignored) {
            }
        };
    } catch (\Throwable $ignored) {
        return;
    }

    // Composer puts its loader before those that are there, so it is loaded first: the site's own
    // `require` of it then gets the same one back. What a file it loads throws is the site's own
    // failure, and goes where it would have gone.
    require_once "$project/vendor/autoload.php";

    try {
        // Laravel asks for BootProviders once every provider is registered and before any has started,
        // which is the moment to listen. This stays registered: PHP passes over the next loader when
        // one takes itself off the list, and that is Composer's.
        $done = false;
        $wait = static function (string $class) use (&$done, $listen): void {
            if (! $done && $class === 'Illuminate\Foundation\Bootstrap\BootProviders') {
                $done = true;
                try {
                    $listen();
                } catch (\Throwable $ignored) {
                }
            }
        };
        spl_autoload_register($wait, true, true);
    } catch (\Throwable $ignored) {
    }
})();

// The file php.ini itself names, which this one took the place of.
if ($kilnThen = get_cfg_var('kiln.prepend')) {
    require $kilnThen;
}
unset($kilnThen);
