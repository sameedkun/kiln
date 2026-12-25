//! Keeping running workers in line with [`Pools`] ([ADR 0014] §2–4).
//!
//! [`Supervisor::reconcile`] is called in a loop. It starts missing workers, restarts exited
//! ones on the same port (backing off when they crash right after starting), and stops workers
//! that are no longer wanted. Process creation sits behind [`Launcher`], so the logic is tested
//! with fake processes and a fake clock.
//!
//! [ADR 0014]: ../../../docs/adr/0014-php-cgi-supervisor.md

use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

use crate::pools::{PoolSpec, Pools, WorkerSpec};

/// A failed exit sooner than this after starting backs off before the restart; later failures
/// restart at once.
pub const CRASH_WINDOW: Duration = Duration::from_secs(1);
/// After a crash loop, a worker up this long counts as running again.
pub const STABLE_AFTER: Duration = Duration::from_secs(10);
pub const MIN_BACKOFF: Duration = Duration::from_millis(250);
pub const MAX_BACKOFF: Duration = Duration::from_secs(5);

/// The same for a project's own app (ADR 0102). Its command builds it first, so a mistake in the
/// code ends it after seconds, not at once, and a program that isn't a server ends well: without
/// a pause either would be built and run again for ever.
pub const APP_SETTLED: Duration = Duration::from_secs(60);
pub const APP_MIN_BACKOFF: Duration = Duration::from_secs(1);
pub const APP_MAX_BACKOFF: Duration = Duration::from_secs(15);

/// Starts worker processes.
pub trait Launcher {
    fn launch(&mut self, pool: &PoolSpec, worker: &WorkerSpec) -> io::Result<Box<dyn Worker>>;
}

/// A running worker process.
pub trait Worker {
    /// `None` while running; `Some(true)` after a clean exit (php-cgi exits 0 when it reaches
    /// `PHP_FCGI_MAX_REQUESTS`), `Some(false)` after a failure or crash. Non-blocking.
    fn exit_status(&mut self) -> Option<bool>;
    /// Its process ID, if it is a process of its own.
    fn pid(&self) -> Option<u32> {
        None
    }
    /// Asks it to stop by itself, without waiting and without starting anything; whether it
    /// could be asked. [`Self::stop`] then waits for it.
    fn ask_to_stop(&mut self) -> bool {
        false
    }
    /// Ends it and waits for it.
    fn stop(&mut self);
}

/// What happened during one [`Supervisor::reconcile`] call, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Started {
        pool: String,
        port: u16,
    },
    /// Exited cleanly after serving its requests (normal recycling), or `crashed` (a failed
    /// exit); restarted after `retry_in`.
    Exited {
        pool: String,
        port: u16,
        crashed: bool,
        retry_in: Duration,
    },
    StartFailed {
        pool: String,
        port: u16,
        error: String,
        retry_in: Duration,
    },
    Stopped {
        pool: String,
        port: u16,
    },
}

/// One worker as `status.json` tells it (the third run's point 17): Kiln counts a process on
/// no port as running only when its worker is up, not merely wanted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkerState {
    pub pool: String,
    pub port: u16,
    /// Its process is running now.
    pub up: bool,
    /// How long it has been up, when the file was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up_for_ms: Option<u64>,
    /// Its last runs crashed quickly: it is restarted after a pause, again and again.
    pub failing: bool,
    /// The process itself, while it is up: what it started can be told from the PC's others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
}

impl WorkerState {
    /// Whether it is really running: up, and not a crash loop's short-lived try.
    #[must_use]
    pub fn running(&self) -> bool {
        self.up && !self.failing
    }
}

/// Everything that determines how a worker is started; a change means a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    kind: crate::pools::PoolKind,
    program: std::path::PathBuf,
    ini: std::path::PathBuf,
    fpm_config: Option<std::path::PathBuf>,
    program_spec: Option<crate::pools::ProgramSpec>,
    max_requests: u32,
}

impl Identity {
    fn is_app(&self) -> bool {
        self.program_spec.as_ref().is_some_and(|s| s.app)
    }

    /// How long one that failed has to be up to count as running again.
    fn settled_after(&self) -> Duration {
        if self.is_app() {
            APP_SETTLED
        } else {
            STABLE_AFTER
        }
    }

    /// The pause before the next start of one that ended after `up`, having waited `before`
    /// the last time; none unless its end was a failure.
    fn backoff(&self, clean: bool, up: Duration, before: Duration) -> Duration {
        if self.is_app() {
            return if up < APP_SETTLED {
                (before * 2).clamp(APP_MIN_BACKOFF, APP_MAX_BACKOFF)
            } else {
                Duration::ZERO
            };
        }
        if !clean && up < CRASH_WINDOW {
            (before * 2).clamp(MIN_BACKOFF, MAX_BACKOFF)
        } else {
            Duration::ZERO
        }
    }
}

struct Slot {
    identity: Identity,
    worker: Option<Box<dyn Worker>>,
    started: Instant,
    backoff: Duration,
    next_start: Instant,
}

/// The running workers, keyed by (pool, port).
pub struct Supervisor<L: Launcher> {
    launcher: L,
    slots: BTreeMap<(String, u16), Slot>,
}

impl<L: Launcher> std::fmt::Debug for Supervisor<L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Supervisor")
            .field("workers", &self.slots.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl<L: Launcher> Supervisor<L> {
    pub fn new(launcher: L) -> Self {
        Self {
            launcher,
            slots: BTreeMap::new(),
        }
    }

    /// Number of workers currently running.
    #[must_use]
    pub fn running(&self) -> usize {
        self.slots.values().filter(|s| s.worker.is_some()).count()
    }

    /// What each worker is doing at `now`, for `status.json`: whether its process runs, since
    /// when, and whether it is failing (its last runs ended quickly in a crash).
    #[must_use]
    pub fn states(&self, now: Instant) -> Vec<WorkerState> {
        self.slots
            .iter()
            .map(|((pool, port), slot)| WorkerState {
                pool: pool.clone(),
                port: *port,
                pid: slot.worker.as_ref().and_then(|w| w.pid()),
                up: slot.worker.is_some(),
                up_for_ms: slot.worker.as_ref().map(|_| {
                    u64::try_from(now.duration_since(slot.started).as_millis()).unwrap_or(u64::MAX)
                }),
                failing: slot.backoff > Duration::ZERO
                    && !(slot.worker.is_some()
                        && now.duration_since(slot.started) >= slot.identity.settled_after()),
            })
            .collect()
    }

    /// Brings the running workers in line with `desired` at time `now`.
    pub fn reconcile(&mut self, desired: &Pools, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        let mut wanted = BTreeMap::new();
        for pool in &desired.pools {
            for worker in &pool.workers {
                wanted.insert((pool.id.clone(), worker.port), (pool, *worker));
            }
        }

        // Stop workers that are no longer wanted, or whose settings changed.
        let stale: Vec<(String, u16)> = self
            .slots
            .iter()
            .filter(|(key, slot)| {
                wanted
                    .get(*key)
                    .is_none_or(|(pool, worker)| identity(pool, *worker) != slot.identity)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            if let Some(mut slot) = self.slots.remove(&key) {
                if let Some(mut worker) = slot.worker.take() {
                    worker.stop();
                }
                events.push(Event::Stopped {
                    pool: key.0,
                    port: key.1,
                });
            }
        }

        for (key, (pool, worker_spec)) in wanted {
            let slot = self.slots.entry(key.clone()).or_insert_with(|| Slot {
                identity: identity(pool, worker_spec),
                worker: None,
                started: now,
                backoff: Duration::ZERO,
                next_start: now,
            });

            if let Some(worker) = slot.worker.as_mut() {
                let Some(clean) = worker.exit_status() else {
                    continue;
                };
                slot.worker = None;
                // Only a failed exit counts as a crash: a busy worker can legitimately reach its
                // request limit within a second.
                let up = now.duration_since(slot.started);
                slot.backoff = slot.identity.backoff(clean, up, slot.backoff);
                // A server of a project's never ends by itself.
                let crashed = !clean || slot.identity.is_app();
                slot.next_start = now + slot.backoff;
                events.push(Event::Exited {
                    pool: key.0.clone(),
                    port: key.1,
                    crashed,
                    retry_in: slot.backoff,
                });
            }

            if now < slot.next_start {
                continue;
            }
            match self.launcher.launch(pool, &worker_spec) {
                Ok(worker) => {
                    slot.worker = Some(worker);
                    slot.started = now;
                    events.push(Event::Started {
                        pool: key.0,
                        port: key.1,
                    });
                }
                Err(e) => {
                    slot.backoff = (slot.backoff * 2).clamp(MIN_BACKOFF, MAX_BACKOFF);
                    slot.next_start = now + slot.backoff;
                    events.push(Event::StartFailed {
                        pool: key.0,
                        port: key.1,
                        error: e.to_string(),
                        retry_in: slot.backoff,
                    });
                }
            }
        }
        events
    }

    /// Stops every worker.
    pub fn stop_all(&mut self) -> Vec<Event> {
        self.reconcile(&Pools::default(), Instant::now())
    }

    /// Every worker stopped because the Windows session ends: those that can be asked are all
    /// asked first, so they close side by side, and nothing is started to do it. Also returns
    /// the pools that were asked; the others are just ended.
    pub fn stop_for_session_end(&mut self) -> (Vec<Event>, Vec<String>) {
        let asked = self
            .slots
            .iter_mut()
            .filter_map(|((pool, _), slot)| {
                let worker = slot.worker.as_mut()?;
                worker.ask_to_stop().then(|| pool.clone())
            })
            .collect();
        (self.stop_all(), asked)
    }
}

fn identity(pool: &PoolSpec, worker: WorkerSpec) -> Identity {
    Identity {
        kind: pool.kind,
        program: pool.program.clone(),
        ini: pool.ini.clone(),
        fpm_config: pool.fpm_config.clone(),
        program_spec: pool.program_spec.clone(),
        max_requests: worker.max_requests,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A project's own app (ADR 0102): a build that fails after seconds, and a program that
    /// ends well, are tried again ever more slowly, and called failing.
    #[test]
    fn an_app_that_keeps_ending_is_failing_however_it_ends() {
        let app = Pools {
            pools: vec![PoolSpec::program(
                "app-shop".into(),
                "go".into(),
                0,
                crate::pools::ProgramSpec {
                    app: true,
                    ..crate::pools::ProgramSpec::default()
                },
            )],
        };
        let world = Rc::new(RefCell::new(World::default()));
        let mut supervisor = Supervisor::new(FakeLauncher(Rc::clone(&world)));
        let mut now = Instant::now();
        supervisor.reconcile(&app, now);
        assert!(supervisor.states(now)[0].running());
        for (clean, pause) in [
            (false, 1),
            (true, 2),
            (false, 4),
            (true, 8),
            (false, 15),
            (true, 15),
        ] {
            now += Duration::from_secs(20);
            world.borrow_mut().exits.insert(0, Some(clean));
            let events = supervisor.reconcile(&app, now);
            assert_eq!(
                events,
                [Event::Exited {
                    pool: "app-shop".into(),
                    port: 0,
                    crashed: true,
                    retry_in: Duration::from_secs(pause),
                }]
            );
            assert!(supervisor.states(now)[0].failing);
            now += Duration::from_secs(pause);
            supervisor.reconcile(&app, now);
            assert!(supervisor.states(now)[0].failing, "only tried again");
        }
        // Up for a while: running, and killed then, it is back at once.
        now += APP_SETTLED;
        assert!(supervisor.states(now)[0].running());
        world.borrow_mut().exits.insert(0, Some(false));
        let events = supervisor.reconcile(&app, now);
        assert!(matches!(events[1], Event::Started { .. }), "{events:?}");
    }

    /// Shared view of the fake processes, so tests can make them exit.
    #[derive(Default)]
    struct World {
        launched: Vec<(String, u16, u32)>,
        /// `None` while running, else whether it exited cleanly.
        exits: BTreeMap<u16, Option<bool>>,
        stopped: Vec<u16>,
        asked: Vec<u16>,
        fail_next: bool,
    }

    struct FakeLauncher(Rc<RefCell<World>>);
    struct FakeWorker(Rc<RefCell<World>>, u16);

    impl Launcher for FakeLauncher {
        fn launch(&mut self, pool: &PoolSpec, w: &WorkerSpec) -> io::Result<Box<dyn Worker>> {
            let mut world = self.0.borrow_mut();
            if world.fail_next {
                world.fail_next = false;
                return Err(io::Error::other("php-cgi.exe not found"));
            }
            world
                .launched
                .push((pool.id.clone(), w.port, w.max_requests));
            world.exits.insert(w.port, None);
            Ok(Box::new(FakeWorker(Rc::clone(&self.0), w.port)))
        }
    }

    impl Worker for FakeWorker {
        fn exit_status(&mut self) -> Option<bool> {
            self.0.borrow().exits.get(&self.1).copied().flatten()
        }
        fn ask_to_stop(&mut self) -> bool {
            let mut world = self.0.borrow_mut();
            assert!(
                world.stopped.is_empty(),
                "all are asked before any is waited for"
            );
            world.asked.push(self.1);
            true
        }
        fn stop(&mut self) {
            let mut world = self.0.borrow_mut();
            world.exits.insert(self.1, Some(false));
            world.stopped.push(self.1);
        }
    }

    fn pools(id: &str, ports: &[u16]) -> Pools {
        Pools {
            pools: vec![PoolSpec::new(
                id.into(),
                "php-cgi.exe".into(),
                "php.ini".into(),
                ports,
                500,
            )],
        }
    }

    fn setup() -> (Rc<RefCell<World>>, Supervisor<FakeLauncher>) {
        let world = Rc::new(RefCell::new(World::default()));
        let supervisor = Supervisor::new(FakeLauncher(Rc::clone(&world)));
        (world, supervisor)
    }

    #[test]
    fn starts_every_worker_with_its_staggered_limit() {
        let (world, mut sup) = setup();
        let events = sup.reconcile(&pools("8.4", &[9101, 9102, 9103]), Instant::now());
        assert_eq!(events.len(), 3);
        assert_eq!(
            world.borrow().launched,
            [
                ("8.4".into(), 9101, 500),
                ("8.4".into(), 9102, 666),
                ("8.4".into(), 9103, 833)
            ]
        );
        assert_eq!(sup.running(), 3);
    }

    #[test]
    fn at_the_sessions_end_every_worker_is_asked_then_stopped_and_none_restarted() {
        let (world, mut sup) = setup();
        sup.reconcile(&pools("8.4", &[9101, 9102]), Instant::now());
        let (events, asked) = sup.stop_for_session_end();
        assert_eq!(events.len(), 2);
        assert_eq!(asked, ["8.4", "8.4"]);
        assert_eq!(world.borrow().asked, [9101, 9102]);
        assert_eq!(world.borrow().stopped, [9101, 9102]);
        assert_eq!(world.borrow().launched.len(), 2, "nothing started again");
        assert_eq!(sup.running(), 0);
    }

    #[test]
    fn a_recycled_worker_restarts_at_once_on_the_same_port() {
        let (world, mut sup) = setup();
        let t0 = Instant::now();
        let desired = pools("8.4", &[9101, 9102]);
        sup.reconcile(&desired, t0);
        world.borrow_mut().exits.insert(9101, Some(true)); // served its 500 requests
        let events = sup.reconcile(&desired, t0 + Duration::from_secs(30));
        assert_eq!(
            events,
            [
                Event::Exited {
                    pool: "8.4".into(),
                    port: 9101,
                    crashed: false,
                    retry_in: Duration::ZERO
                },
                Event::Started {
                    pool: "8.4".into(),
                    port: 9101
                }
            ]
        );
        assert_eq!(world.borrow().launched.len(), 3);
    }

    #[test]
    fn a_crashing_worker_backs_off_up_to_the_cap() {
        let (world, mut sup) = setup();
        let desired = pools("8.4", &[9101]);
        let mut now = Instant::now();
        sup.reconcile(&desired, now);
        let mut waits = Vec::new();
        for _ in 0..8 {
            world.borrow_mut().exits.insert(9101, Some(false)); // fails right after starting
            now += Duration::from_millis(10);
            for event in sup.reconcile(&desired, now) {
                if let Event::Exited {
                    retry_in, crashed, ..
                } = event
                {
                    assert!(crashed);
                    waits.push(retry_in);
                }
            }
            // Nothing restarts before the back-off has passed.
            assert_eq!(sup.running(), 0);
            now += waits.last().copied().unwrap_or_default();
            sup.reconcile(&desired, now);
            assert_eq!(sup.running(), 1);
        }
        assert_eq!(waits[0], MIN_BACKOFF);
        assert_eq!(waits[1], MIN_BACKOFF * 2);
        assert_eq!(*waits.last().unwrap(), MAX_BACKOFF);
    }

    #[test]
    fn a_crash_looping_worker_isnt_counted_as_running_until_it_stays_up() {
        let (world, mut sup) = setup();
        let desired = pools("queue-shop", &[0]);
        let mut now = Instant::now();
        sup.reconcile(&desired, now);
        assert!(sup.states(now)[0].running());
        // It fails right after starting: down, then up again for a moment, failing.
        world.borrow_mut().exits.insert(0, Some(false));
        now += Duration::from_millis(10);
        sup.reconcile(&desired, now);
        let down = &sup.states(now)[0];
        assert!(!down.up && down.failing && !down.running());
        now += MIN_BACKOFF;
        sup.reconcile(&desired, now);
        let retried = &sup.states(now)[0];
        assert!(retried.up && retried.failing && !retried.running());
        // Up long enough, it runs again.
        now += STABLE_AFTER;
        sup.reconcile(&desired, now);
        assert!(sup.states(now)[0].running());
        assert_eq!(sup.states(now)[0].up_for_ms, Some(10_000));
    }

    #[test]
    fn a_busy_worker_recycling_within_a_second_is_not_a_crash() {
        let (world, mut sup) = setup();
        let desired = pools("8.4", &[9101]);
        let now = Instant::now();
        sup.reconcile(&desired, now);
        // Reached its request limit 200 ms after starting: clean exit, restart at once.
        world.borrow_mut().exits.insert(9101, Some(true));
        let events = sup.reconcile(&desired, now + Duration::from_millis(200));
        assert!(matches!(
            &events[0],
            Event::Exited { crashed: false, retry_in, .. } if retry_in.is_zero()
        ));
        assert!(matches!(&events[1], Event::Started { .. }));
    }

    #[test]
    fn a_late_failure_restarts_at_once_but_is_reported() {
        let (world, mut sup) = setup();
        let desired = pools("8.4", &[9101]);
        let now = Instant::now();
        sup.reconcile(&desired, now);
        world.borrow_mut().exits.insert(9101, Some(false));
        let events = sup.reconcile(&desired, now + Duration::from_secs(60));
        assert!(matches!(
            &events[0],
            Event::Exited { crashed: true, retry_in, .. } if retry_in.is_zero()
        ));
        assert!(matches!(&events[1], Event::Started { .. }));
    }

    #[test]
    fn launch_failures_are_retried_with_back_off() {
        let (world, mut sup) = setup();
        let desired = pools("8.4", &[9101]);
        let now = Instant::now();
        world.borrow_mut().fail_next = true;
        let events = sup.reconcile(&desired, now);
        assert!(
            matches!(&events[0], Event::StartFailed { retry_in, .. } if *retry_in == MIN_BACKOFF)
        );
        assert_eq!(
            sup.reconcile(&desired, now + Duration::from_millis(100)),
            Vec::new()
        );
        let events = sup.reconcile(&desired, now + MIN_BACKOFF);
        assert!(matches!(&events[0], Event::Started { .. }));
    }

    #[test]
    fn removed_or_changed_workers_are_stopped_and_new_ones_started() {
        let (world, mut sup) = setup();
        let now = Instant::now();
        sup.reconcile(&pools("8.4", &[9101, 9102]), now);
        // Switch to another version on other ports: old workers go, new ones start.
        let events = sup.reconcile(&pools("8.5", &[9201, 9202]), now);
        let stopped: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, Event::Stopped { .. }))
            .collect();
        assert_eq!(stopped.len(), 2);
        assert_eq!(world.borrow().stopped, [9101, 9102]);
        assert_eq!(sup.running(), 2);

        // Same port, different limit: restarted with the new setting.
        let mut changed = pools("8.5", &[9201, 9202]);
        changed.pools[0].workers[0].max_requests = 50;
        sup.reconcile(&changed, now);
        assert_eq!(
            world.borrow().launched.last(),
            Some(&("8.5".into(), 9201, 50))
        );

        sup.stop_all();
        assert_eq!(sup.running(), 0);
    }
}
