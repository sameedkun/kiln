//! `kiln queue show|retry|forget <site>` ([ADR 0107]): how many jobs wait in a Laravel app's queue,
//! and which failed. The app itself is asked, with its own PHP, so whatever keeps its jobs, a
//! database, Redis, a file, is read as it reads it.
//!
//! [ADR 0107]: ../../../docs/adr/0107-the-queue.md

use std::path::PathBuf;

use kiln_state::{PhpRecord, StateStore};
use serde_json::{Value, json};

/// Asks the app, and does the one thing `KILN_QUEUE` names first. In one run, so what it answers
/// is how things stand after. `queue:retry` itself ends well for a job it can't find: whether it
/// is there is asked first.
///
/// Not told: a job's payload, which has the data it was given.
const ASK: &str = r"
require 'vendor/autoload.php';
$app = require 'bootstrap/app.php';
$kernel = $app->make('Illuminate\Contracts\Console\Kernel');
$kernel->bootstrap();
$ask = json_decode(getenv('KILN_QUEUE'), true);
$config = $app->make('config');
$failer = $app->make('queue.failer');
$answer = ['done' => 0, 'missing' => false, 'error' => null, 'elsewhere' => []];
$first = function ($text) {
    $line = trim((string) strtok((string) $text, chr(10)));
    return mb_substr($line, 0, 400);
};
$table = in_array($config->get('queue.failed.driver', 'database'), ['database', 'database-uuids'], true) && $config->get('queue.failed.table')
    ? function () use ($app, $config) {
        return $app->make('db')->connection($config->get('queue.failed.database'))->table($config->get('queue.failed.table'));
    } : null;
$count = function () use ($failer, $table) {
    return $table ? $table()->count() : count($failer->all());
};
$key = $config->get('queue.failed.driver') === 'database-uuids' ? 'uuid' : 'id';
$job = function ($f, $whole) use ($first, $key) {
    $f = (object) $f;
    $payload = json_decode((string) ($f->payload ?? ''), true) ?: [];
    $at = $f->failed_at ?? null;
    $about = [
        'id' => (string) ($f->{$key} ?? $f->id ?? ''),
        'job' => (string) ($payload['displayName'] ?? $payload['job'] ?? 'a job'),
        'connection' => (string) ($f->connection ?? ''),
        'queue' => (string) ($f->queue ?? ''),
        'at' => is_numeric($at) ? (int) $at : (strtotime((string) $at) ?: 0),
        'error' => $first($f->exception ?? ''),
    ];
    return $whole ? $about + ['exception' => mb_strcut((string) ($f->exception ?? ''), 0, 65536)] : $about;
};
try {
    if ($ask['do'] === 'job') {
        $found = $failer->find($ask['id']);
        $answer['missing'] = ! $found;
        $answer['job'] = $found ? $job($found, true) : null;
    } elseif ($ask['do'] === 'retry' || $ask['do'] === 'forget') {
        $before = $count();
        if ($ask['id'] !== 'all' && ! $failer->find($ask['id'])) {
            $answer['missing'] = true;
        } elseif ($ask['do'] === 'retry') {
            // Each goes back to the connection it was made on, which the app may not use any more.
            foreach ($ask['id'] === 'all' ? $failer->all() : [$failer->find($ask['id'])] as $f) {
                $f = (object) $f;
                if (($f->connection ?? '') !== $config->get('queue.default')) {
                    $answer['elsewhere'][] = (string) ($f->connection ?? '');
                }
            }
            $answer['elsewhere'] = array_values(array_unique($answer['elsewhere']));
            $kernel->call('queue:retry', ['id' => [$ask['id']]]);
        } elseif ($ask['id'] === 'all') {
            $failer->flush();
        } else {
            $failer->forget($ask['id']);
        }
        $answer['done'] = max(0, $before - $count());
    }
} catch (Throwable $e) {
    $answer['error'] = $first($e->getMessage());
}
$name = (string) $config->get('queue.default');
$own = (array) $config->get('queue.connections.'.$name, []);
$answer['connection'] = $name;
$answer['driver'] = (string) ($own['driver'] ?? '');
// The one queue a worker takes that is started without naming any.
$answer['worker_queue'] = (string) ($own['queue'] ?? 'default');
$answer['failed_total'] = 0;
$answer['failed'] = [];
$answer['failed_error'] = null;
try {
    $answer['failed_total'] = $count();
    $all = $table ? $table()->orderByDesc('id')->limit(50)->get()->all() : array_slice(array_values((array) $failer->all()), 0, 50);
    foreach ($all as $f) {
        $answer['failed'][] = $job($f, false);
    }
} catch (Throwable $e) {
    $answer['failed_error'] = $first($e->getMessage());
}
$answer['queues'] = [];
$answer['queue_error'] = null;
try {
    if (! in_array($answer['driver'], ['', 'sync', 'null', 'deferred', 'background'], true)) {
        $names = [(string) ($own['queue'] ?? 'default')];
        if ($answer['driver'] === 'database') {
            $jobs = $app->make('db')->connection($own['connection'] ?? null)->table($own['table'] ?? 'jobs');
            $names = array_merge($names, $jobs->distinct()->pluck('queue')->all());
        }
        foreach ($answer['failed'] as $f) {
            if ($f['connection'] === $name) {
                $names[] = $f['queue'];
            }
        }
        $queue = $app->make('queue')->connection();
        foreach (array_slice(array_unique(array_filter($names)), 0, 20) as $q) {
            $answer['queues'][] = ['queue' => $q, 'jobs' => (int) $queue->size($q)];
        }
    }
} catch (Throwable $e) {
    $answer['queue_error'] = $first($e->getMessage());
}
echo PHP_EOL, 'KILN-QUEUE:', json_encode($answer, JSON_INVALID_UTF8_SUBSTITUTE), PHP_EOL;
";

/// A Laravel site, the PHP it runs, and whether Kiln has a queue worker for it.
struct App {
    host: String,
    project: PathBuf,
    php: PhpRecord,
    /// `None`: Kiln has none. Else whether it should be running.
    worker: Option<bool>,
}

fn app(store: &StateStore, name: &str) -> Result<App, String> {
    let tld = kiln_runtime::tld(store).map_err(|e| e.to_string())?;
    let host = kiln_sites::full_name(name, &tld)?;
    let site = crate::web::resolved(store)?
        .sites
        .into_iter()
        .find(|s| s.host == host)
        .ok_or_else(|| format!("Kiln serves no site called {host} (see `kiln sites`)"))?;
    if site.driver != kiln_sites::Driver::Laravel {
        return Err(format!(
            "{host} isn't a Laravel app: the queue is Laravel's"
        ));
    }
    let php = kiln_runtime::php_for_dir(store, &site.project)
        .map_err(|e| e.to_string())?
        .php
        .php
        .ok_or_else(|| format!("Kiln has no PHP for {host}: `kiln php install` first"))?;
    let worker = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|s| s.kind == "queue" && s.project.as_ref() == Some(&site.project))
        .map(|s| s.enabled);
    Ok(App {
        host: site.main_host().to_string(),
        project: site.project,
        php,
        worker,
    })
}

/// A failed job's id, as Laravel makes them: a number or a UUID. It goes to the app as a value,
/// and `-` or a pattern would mean something else to `queue:retry`.
fn check_id(id: &str) -> Result<(), String> {
    let plain = !id.starts_with('-')
        && !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain
        .then_some(())
        .ok_or_else(|| format!("{id:?} isn't a failed job's id (`kiln queue show` lists them)"))
}

fn ask(app: &App, what: &str, id: &str) -> Result<Value, String> {
    let env = [(
        "KILN_QUEUE".to_owned(),
        json!({"do": what, "id": id}).to_string(),
    )];
    let line = crate::app_databases::ask(&app.project, &app.php, ASK, &env, "KILN-QUEUE:")?;
    let mut answer: Value = serde_json::from_str(&line)
        .map_err(|e| format!("{}'s app answered something else: {e}", app.host))?;
    if let Some(error) = answer["error"].as_str() {
        return Err(format!("{}: {error}", app.host));
    }
    if answer["missing"] == true {
        return Err(format!(
            "{} has no failed job {id} any more (`kiln queue show {}` lists them)",
            app.host, app.host
        ));
    }
    answer["host"] = app.host.as_str().into();
    answer["worker"] = app.worker.into();
    answer["project"] = app.project.to_string_lossy().into();
    if let Some(map) = answer.as_object_mut() {
        for key in ["error", "missing"] {
            map.remove(key);
        }
    }
    Ok(answer)
}

fn many(n: u64, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Whether jobs that wait will be run, in a sentence; empty when nothing waits for a worker.
fn about_worker(answer: &Value) -> Option<String> {
    if answer["queues"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    Some(match answer["worker"].as_bool() {
        Some(true) => {
            let own = answer["worker_queue"].as_str().unwrap_or("default");
            let left: Vec<&str> = answer["queues"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|q| q["jobs"].as_u64().unwrap_or_default() > 0)
                .filter_map(|q| q["queue"].as_str())
                .filter(|q| *q != own)
                .collect();
            if left.is_empty() {
                "Kiln runs a queue worker for it.".to_owned()
            } else {
                format!(
                    "Kiln's queue worker takes only {own}: for {}, run `php artisan queue:work --queue={}`.",
                    left.join(" and "),
                    left.join(",")
                )
            }
        }
        Some(false) => "Its queue worker is stopped: jobs wait until one runs.".to_owned(),
        None => format!(
            "Kiln runs no queue worker for it: jobs wait until one runs (`kiln service add queue --project \"{}\"`).",
            answer["project"].as_str().unwrap_or("<folder>")
        ),
    })
}

/// The queue in words, for a terminal.
fn text(answer: &Value) -> Vec<String> {
    let of = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let mut lines = Vec::new();
    let driver = of(&answer["driver"]);
    if let Some(error) = answer["queue_error"].as_str() {
        lines.push(format!("The queue can't be read: {error}"));
    } else if driver == "sync" {
        lines.push(
            "Jobs run at once, in the request that makes them (QUEUE_CONNECTION=sync).".into(),
        );
    } else {
        for q in answer["queues"].as_array().into_iter().flatten() {
            let jobs = q["jobs"].as_u64().unwrap_or_default();
            lines.push(format!("{}: {}", of(&q["queue"]), many(jobs, "job")));
        }
        lines.extend(about_worker(answer));
    }
    lines.push(String::new());
    let failed = answer["failed"].as_array().cloned().unwrap_or_default();
    if let Some(error) = answer["failed_error"].as_str() {
        lines.push(format!("Failed jobs can't be read: {error}"));
        return lines;
    }
    if failed.is_empty() {
        lines.push("No failed jobs.".into());
        return lines;
    }
    let total = answer["failed_total"].as_u64().unwrap_or_default();
    let shown = failed.len() as u64;
    lines.push(if total > shown {
        format!("{} failed, the newest {shown}:", many(total, "job"))
    } else {
        format!("{} failed:", many(total, "job"))
    });
    for f in &failed {
        lines.push(format!(
            "  {}  {} on {}",
            of(&f["id"]),
            of(&f["job"]),
            of(&f["queue"])
        ));
        lines.push(format!("      {}", of(&f["error"])));
    }
    lines
}

/// `kiln queue show <site> [id]`.
pub fn show(site: &str, id: Option<&str>) -> Result<(), String> {
    let app = app(&crate::web::open_store()?, site)?;
    let Some(id) = id else {
        let answer = ask(&app, "list", "")?;
        for line in text(&answer) {
            say!("{line}");
        }
        crate::out::data(answer);
        return Ok(());
    };
    check_id(id)?;
    let job = ask(&app, "job", id)?["job"].take();
    say!(
        "{} on {}",
        job["job"].as_str().unwrap_or_default(),
        job["queue"].as_str().unwrap_or_default()
    );
    say!("{}", job["exception"].as_str().unwrap_or_default());
    crate::out::data(job);
    Ok(())
}

/// `kiln queue retry <site> <id|all>`: back onto its queue, where a worker runs it again.
pub fn retry(site: &str, id: &str) -> Result<(), String> {
    check_id(id)?;
    let app = app(&crate::web::open_store()?, site)?;
    let answer = ask(&app, "retry", id)?;
    let done = answer["done"].as_u64().unwrap_or_default();
    if id == "all" && done == 0 {
        say!("{} has no failed jobs.", app.host);
    } else {
        say!("Back on the queue: {}.", many(done.max(1), "job"));
        let elsewhere: Vec<&str> = answer["elsewhere"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect();
        if !elsewhere.is_empty() {
            say!(
                "The app's queue is {} now, and they went back to {}, where they were: `php artisan queue:work {}` runs them.",
                answer["connection"].as_str().unwrap_or_default(),
                elsewhere.join(" and "),
                elsewhere[0]
            );
        } else if let Some(worker) = about_worker(&answer) {
            say!("{worker}");
        }
    }
    crate::out::data(answer);
    Ok(())
}

/// `kiln queue forget <site> <id|all>`: deleted from the failed jobs, asked first.
pub fn forget(site: &str, id: &str, yes: bool) -> Result<(), String> {
    check_id(id)?;
    let app = app(&crate::web::open_store()?, site)?;
    let which = if id == "all" {
        let total = ask(&app, "list", "")?["failed_total"]
            .as_u64()
            .unwrap_or_default();
        if total == 0 {
            say!("{} has no failed jobs.", app.host);
            return Ok(());
        }
        if total == 1 {
            "its failed job".to_owned()
        } else {
            format!("its {total} failed jobs")
        }
    } else {
        let job = ask(&app, "job", id)?["job"].take();
        format!("the failed job {}", job["job"].as_str().unwrap_or(id))
    };
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary: format!("Delete {which} of {}", app.host),
            changes: vec![kiln_ops::Change {
                target: format!("{}'s failed jobs", app.host),
                before: Some(which.clone()),
                after: None,
            }],
        });
    }
    let question = format!("Delete {which}? A deleted job can't be run again.");
    if !yes && !crate::apply::confirm(&question) {
        say!("Nothing was deleted.");
        return Ok(());
    }
    let answer = ask(&app, "forget", id)?;
    say!("Deleted {which}.");
    crate::out::data(answer);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_id_reaches_the_app() {
        for id in ["7", "all", "a1b2c3d4-0000-4000-8000-000000000001"] {
            assert_eq!(check_id(id), Ok(()));
        }
        for id in ["", "-1", "--queue=x", "1 2", "1;2", "ä", &"1".repeat(65)] {
            assert!(check_id(id).is_err(), "{id}");
        }
    }

    #[test]
    fn the_words_say_what_waits_what_failed_and_whether_anything_runs_it() {
        let mut answer = json!({
            "driver": "database", "worker": null, "queue_error": null, "failed_error": null,
            "queues": [{"queue": "default", "jobs": 1}, {"queue": "mail", "jobs": 3}],
            "failed_total": 60,
            "failed": [{"id": "7", "job": "App\\Jobs\\Send", "queue": "mail", "error": "RuntimeException: no"}],
        });
        let words = text(&answer).join("\n");
        for part in [
            "default: 1 job\nmail: 3 jobs",
            "Kiln runs no queue worker",
            "60 jobs failed, the newest 1:",
            "7  App\\Jobs\\Send on mail",
            "RuntimeException: no",
        ] {
            assert!(words.contains(part), "{part} in {words}");
        }
        // A worker that is started plainly takes one queue only.
        answer["worker"] = true.into();
        answer["worker_queue"] = "default".into();
        let words = text(&answer).join("\n");
        assert!(words.contains("takes only default: for mail"), "{words}");
        answer["queues"][1]["jobs"] = 0.into();
        assert!(
            text(&answer)
                .join("\n")
                .contains("runs a queue worker for it")
        );
        answer["worker"] = false.into();
        assert!(text(&answer).join("\n").contains("worker is stopped"));
        answer["failed_error"] = "no such table: failed_jobs".into();
        assert!(text(&answer).join("\n").contains("no such table"));

        let sync = json!({"driver": "sync", "queues": [], "failed": [], "failed_total": 0});
        assert_eq!(text(&sync).len(), 3);
        assert_eq!(about_worker(&sync), None);
    }
}
