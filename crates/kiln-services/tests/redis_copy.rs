//! Copying keys between two real, throwaway Redis servers, with things happening meanwhile that
//! only a test can time. It needs Redis's programs, so these tests are ignored unless asked for:
//!
//! ```powershell
//! $env:KILN_TEST_REDIS = "$env:LOCALAPPDATA\Kiln\services\bin\redis\8.10.3"
//! cargo test -p kiln-services --test redis_copy -- --ignored
//! ```
//!
//! `KILN_TEST_REDIS_SOURCE` names another tool's programs to run the source with.
//! `kiln migrate databases` itself is in `kiln-cli`'s `tests/redis.rs`.

mod redis;

use std::cell::{Cell, RefCell};

use kiln_services::redis_copy::{Copied, Copy, Server};
use kiln_services::resp::Reply;
use redis::{Redis, programs};

struct Two {
    _dir: tempfile::TempDir,
    from: Redis,
    to: Redis,
}

fn two() -> Two {
    let dir = tempfile::tempdir().unwrap();
    let kilns = programs("KILN_TEST_REDIS", None);
    let theirs = programs("KILN_TEST_REDIS_SOURCE", Some("KILN_TEST_REDIS"));
    Two {
        from: Redis::serve(&theirs, &dir.path().join("from"), ""),
        to: Redis::serve(&kilns, &dir.path().join("to"), ""),
        _dir: dir,
    }
}

fn on(redis: &Redis) -> Server {
    Server::open(redis.port, "", &redis.password).unwrap()
}

#[allow(clippy::unnecessary_wraps)] // it is what a copy asks
fn goes_on() -> Result<(), String> {
    Ok(())
}

fn check(copy: Copy, to: &mut Server) -> Copied {
    copy.check(to, &goes_on, &mut |_, _, _| {}).unwrap()
}

fn text(reply: &Reply) -> String {
    reply.clone().text().unwrap()
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_key_that_changes_meanwhile_is_copied_as_it_was_at_one_moment() {
    let two = two();
    two.from.run(0, "SET calm 1\nRPUSH queue a b c\nHSET h f 1");
    std::thread::scope(|scope| {
        let (done, seen) = std::sync::mpsc::channel::<()>();
        let from = &two.from;
        scope.spawn(move || {
            let mut writer = from.open();
            let mut n = 0_u32;
            while seen.try_recv().is_err() {
                n += 1;
                writer.add(&[b"RPUSH", b"queue", n.to_string().as_bytes()]);
                writer.add(&[b"HSET", b"h", b"f", n.to_string().as_bytes()]);
                writer.answers().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        let (mut source, mut dest) = (on(&two.from), on(&two.to));
        for number in 0..6 {
            dest.select(number).unwrap();
            let copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
            // The reference is what was read: that the source went on changes nothing.
            let copied = check(copy, &mut dest);
            assert_eq!(copied.differences, [] as [String; 0]);
            assert_eq!(copied.same, 3);
        }
        done.send(()).unwrap();
    });
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn what_was_there_is_never_replaced_and_is_said() {
    let two = two();
    two.from.run(0, "SET a 1\nSET b 2\nSET c 3");
    two.to.run(0, "SET a 1\nSET b mine");
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
    let copied = check(copy, &mut dest);
    assert_eq!(copied.same, 2);
    assert_eq!(copied.differences, ["\"b\": its value differs"]);
    assert_eq!(text(&two.to.run(0, "GET b")[0]), "mine");
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_copy_that_breaks_off_takes_away_only_what_is_still_its_own() {
    let two = two();
    for n in 0..1_000 {
        two.from.run(0, &format!("SET key{n} {n}"));
    }
    two.to.run(0, "SET key5 5");
    // After some keys, an app writes to one that was copied, and makes one; then the user stops it.
    let asked = Cell::new(0);
    let theirs = RefCell::new(None);
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() < 4 {
            return Ok(());
        }
        let mut app = two.to.open();
        let key = std::iter::repeat_with(|| app.ask(&[b"RANDOMKEY"]).unwrap().bytes().unwrap())
            .find(|k| k != b"key5")
            .unwrap();
        app.ask(&[b"SET", &key, b"changed"]).unwrap();
        app.ask(&[b"SET", b"its-own", b"x"]).unwrap();
        *theirs.borrow_mut() = Some(key);
        Err("you stopped it".to_owned())
    };
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let failure = Copy::load(&mut source, &mut dest, 1, &stop, &mut |_, _, _| {}).unwrap_err();
    assert_eq!(failure.why, "you stopped it");
    assert!(failure.left);
    // What was there, what was changed and what was made meanwhile: these three and no others.
    assert_eq!(two.to.run(0, "DBSIZE")[0], Reply::Number(3));
    assert_eq!(text(&two.to.run(0, "GET key5")[0]), "5");
    let key = String::from_utf8(theirs.borrow().clone().unwrap()).unwrap();
    assert_eq!(text(&two.to.run(0, &format!("GET {key}"))[0]), "changed");
    assert_eq!(two.from.run(0, "DBSIZE")[0], Reply::Number(1_000));

    // With nobody else there, nothing is left.
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() < 4 {
            Ok(())
        } else {
            Err("stopped".to_owned())
        }
    };
    dest.select(1).unwrap();
    let failure = Copy::load(&mut source, &mut dest, 1, &stop, &mut |_, _, _| {}).unwrap_err();
    assert!(!failure.left);
    assert_eq!(two.to.run(1, "DBSIZE")[0], Reply::Number(0));
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_source_that_goes_away_leaves_nothing_behind() {
    let mut two = two();
    for n in 0..1_000 {
        two.from.run(0, &format!("SET key{n} {n}"));
    }
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let asked = Cell::new(0);
    let from = RefCell::new(&mut two.from);
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() == 4 {
            from.borrow_mut().kill();
        }
        Ok(())
    };
    let failure = Copy::load(&mut source, &mut dest, 1, &stop, &mut |_, _, _| {}).unwrap_err();
    assert!(!failure.left, "{failure:?}");
    assert_eq!(two.to.run(0, "DBSIZE")[0], Reply::Number(0));
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn keys_whose_time_ends_never_become_ones_that_stay() {
    let two = two();
    for n in 0..300 {
        // From already as good as over to well after the copy.
        two.from.run(
            0,
            &format!("SET short{n} x PX {}\nSET long{n} x PX 600000", 1 + n),
        );
    }
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    let copied = check(copy, &mut dest);
    assert_eq!(copied.differences, [] as [String; 0]);
    assert_eq!(copied.same, 300);
    for left in two.to.run(0, &"RANDOMKEY\n".repeat(50)) {
        let left = text(&left);
        assert!(left.starts_with("long"), "{left}");
        let Reply::Number(ms) = two.to.run(0, &format!("PTTL {left}"))[0] else {
            panic!()
        };
        assert!((500_000..=600_000).contains(&ms), "{ms}");
    }
}

/// A field that goes by itself mustn't cover for what else is wrong with its hash.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_field_that_ended_covers_for_nothing_else() {
    let two = two();
    for key in ["fine", "changed", "missing"] {
        two.from.run(
            0,
            &format!("HSET {key} token t balance 100\nHPEXPIRE {key} 600 FIELDS 1 token"),
        );
    }
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    two.to.run(0, "HSET changed balance 999\nDEL missing");
    let copied = check(copy, &mut dest);
    assert_eq!(
        copied.differences,
        [
            "\"changed\": its value differs",
            "\"missing\": it isn't there"
        ]
    );
    assert_eq!(copied.same, 1);
}

/// Keys that ended don't make room for somebody else's.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn keys_of_something_else_are_said_though_as_many_ended() {
    let two = two();
    two.from
        .run(0, "SET stays 1\nSET a 1 PX 500\nSET b 1 PX 500");
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(800));
    two.to.run(0, "SET own1 x\nSET own2 x");
    let copied = check(copy, &mut dest);
    assert_eq!((copied.same, copied.expired), (1, 2));
    assert_eq!(copied.differences.len(), 1);
    assert!(copied.differences[0].starts_with("2 more key(s) are there"));
}

/// Copies with `meanwhile` run on the source once some keys are through; what looking at it again
/// says.
fn settled(two: &Two, meanwhile: &dyn Fn(&mut kiln_services::resp::Connection)) -> Vec<String> {
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() == 4 {
            meanwhile(&mut two.from.open());
        }
        Ok(())
    };
    let mut copy = Copy::load(&mut source, &mut dest, 1, &stop, &mut |_, _, _| {}).unwrap();
    assert!(asked.get() > 4, "it was over before anything happened");
    copy.settle(&mut source, &goes_on).unwrap();
    check(copy, &mut dest).differences
}

/// What moves from one key to another while they are read is in the copy twice or not at all, with
/// each key as it was read. The source is looked at again.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_source_that_moved_while_it_was_copied_isnt_called_the_same() {
    let two = two();
    for n in 0..1_500 {
        two.from.run(0, &format!("SET key{n} {n}"));
    }
    two.to.run(1, "SET not mine");
    // Nothing happened, or only elsewhere on that server.
    assert_eq!(settled(&two, &|_| {}), [] as [String; 0]);
    two.to.run(0, "FLUSHDB");
    let elsewhere = settled(&two, &|app| {
        app.ask(&[b"SELECT", b"3"]).unwrap();
        app.ask(&[b"SET", b"key1", b"x"]).unwrap();
    });
    assert_eq!(elsewhere, [] as [String; 0]);

    two.to.run(0, "FLUSHDB");
    let renamed = settled(&two, &|app| {
        for n in 0..1_500 {
            app.add(&[
                b"RENAME",
                format!("key{n}").as_bytes(),
                format!("other{n}").as_bytes(),
            ]);
        }
        app.answers().unwrap();
    });
    assert_eq!(renamed.len(), 1, "{renamed:?}");
    assert!(
        renamed[0].contains("came") && renamed[0].contains("went"),
        "{renamed:?}"
    );

    // A job taken from one list and put into another, as a queue's worker does.
    two.to.run(0, "FLUSHDB");
    two.from.run(0, "RPUSH q a b c d\nRPUSH q:reserved z");
    let jobs = settled(&two, &|app| {
        app.ask(&[b"RPOPLPUSH", b"q", b"q:reserved"]).unwrap();
    });
    // Had both been read before it or after it, the copy would be right: then the names say so.
    let there = two.to.run(0, "LLEN q\nLLEN q:reserved");
    let whole = there == [Reply::Number(3), Reply::Number(2)];
    assert_eq!(jobs.is_empty(), whole, "{jobs:?} {there:?}");
}

/// While something writes all the time, no moment can be found at which the copy was right.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_source_that_never_rests_is_said() {
    let two = two();
    two.from.run(0, "SET a 1\nSET b 2\nRPUSH q 1");
    std::thread::scope(|scope| {
        let (done, seen) = std::sync::mpsc::channel::<()>();
        let from = &two.from;
        scope.spawn(move || {
            let mut app = from.open();
            while seen.try_recv().is_err() {
                // The list is as it was again after each pair.
                app.add(&[b"RPUSH", b"q", b"2"]);
                app.add(&[b"RPOP", b"q"]);
                app.answers().unwrap();
            }
        });
        let (mut source, mut dest) = (on(&two.from), on(&two.to));
        let mut copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
        copy.settle(&mut source, &goes_on).unwrap();
        done.send(()).unwrap();
        assert_ne!(check(copy, &mut dest).differences, [] as [String; 0]);
    });
}

/// Fills the first database of the source with `count` small keys.
fn many(from: &Redis, count: u32) {
    let mut app = from.open();
    for n in 0..count {
        app.add(&[b"SET", format!("key{n}").as_bytes(), b"x"]);
        if n % 500 == 499 {
            app.answers().unwrap();
        }
    }
    app.answers().unwrap();
}

/// Each key is watched, whichever connection has it: one that is written to all the time with the
/// value it has is seen by nothing else.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_key_that_is_written_to_is_noticed_wherever_it_is_among_many() {
    let two = two();
    many(&two.from, 3_500);
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    for (number, key) in ["key0", "key777", "key1500", "key2222", "key3000", "key3499"]
        .iter()
        .enumerate()
    {
        dest.select(u32::try_from(number).unwrap()).unwrap();
        let mut copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
        let writes = || {
            let mut app = two.from.open();
            app.ask(&[b"SET", key.as_bytes(), b"x"]).map(|_| ())
        };
        copy.settle(&mut source, &writes).unwrap();
        let said = check(copy, &mut dest).differences;
        assert_eq!(said.len(), 1, "{key}: {said:?}");
        assert!(said[0].contains("writes to the original"), "{said:?}");
    }
}

/// Redis goes through all a connection watches for each key it is to watch as well, and serves
/// nobody meanwhile: with every key on one, the original's own apps waited for seconds.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn the_original_goes_on_serving_its_apps_while_many_keys_are_looked_at_again() {
    let two = two();
    many(&two.from, 50_000);
    // With the limit it starts with, which is the machine's, and with room for a few more only.
    for (number, most, watching) in [(0, None, 50..=60), (1, Some(60), 5..=20)] {
        if let Some(most) = most {
            two.from.run(0, &format!("CONFIG SET maxclients {most}"));
        }
        let (mut source, mut dest) = (on(&two.from), on(&two.to));
        dest.select(number).unwrap();
        let mut copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
        let (done, seen) = std::sync::mpsc::channel::<()>();
        let mut app = two.from.open();
        // Judged after both have ended: a test that fails in between would wait for ever.
        let (longest, asked, clients) = std::thread::scope(|scope| {
            let app = scope.spawn(move || {
                let mut longest = std::time::Duration::ZERO;
                while seen.try_recv().is_err() {
                    let began = std::time::Instant::now();
                    app.ask(&[b"PING"]).unwrap();
                    longest = longest.max(began.elapsed());
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                longest
            });
            let (asked, clients) = (Cell::new(0_u32), Cell::new(0_usize));
            let looking = RefCell::new(two.from.open());
            let stop = || {
                asked.set(asked.get() + 1);
                if asked.get().is_multiple_of(20) {
                    let all = looking.borrow_mut().ask(&[b"CLIENT", b"LIST"]).unwrap();
                    clients.set(clients.get().max(text(&all).lines().count()));
                }
                Ok(())
            };
            copy.settle(&mut source, &stop).unwrap();
            done.send(()).unwrap();
            (app.join().unwrap(), asked.get(), clients.get())
        });
        // It can be stopped while the keys are being watched, too.
        assert!(asked > 600, "{asked}");
        assert!(watching.contains(&clients), "{clients}");
        println!("{most:?} clients: the longest wait was {longest:?}");
        assert!(
            longest < std::time::Duration::from_millis(500),
            "{longest:?}"
        );
        let copied = check(copy, &mut dest);
        assert_eq!(copied.differences, [] as [String; 0]);
        assert_eq!(copied.same, 50_000);
    }
}

/// A key's end counts as a change to who watches it. A look that takes long mustn't take that for
/// something that writes: the next one leaves out what may end during it.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn keys_that_end_during_a_long_look_arent_taken_for_writes() {
    let two = two();
    two.from
        .run(0, "SET stays 1\nSET first 1 PX 7000\nSET second 1 PX 14500");
    let began = std::time::Instant::now();
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let mut copy = Copy::load(&mut source, &mut dest, 1, &goes_on, &mut |_, _, _| {}).unwrap();
    // A look asks three times: before it watches, before it lists the keys, before it reads them.
    let asked = Cell::new(0_u32);
    let slow = || {
        asked.set(asked.get() + 1);
        let until = match asked.get() {
            2 => 7_200,
            5 => 14_700,
            _ => 0,
        };
        let until = std::time::Duration::from_millis(until);
        std::thread::sleep(until.saturating_sub(began.elapsed()));
        Ok(())
    };
    copy.settle(&mut source, &slow).unwrap();
    assert_eq!(asked.get(), 6, "the second look was enough");
    let copied = check(copy, &mut dest);
    assert_eq!(copied.differences, [] as [String; 0]);
    assert_eq!((copied.same, copied.expired), (1, 2));
}

/// A server can close a connection that is idle.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_connection_that_was_closed_is_made_anew() {
    let two = two();
    two.from.run(0, "SET a 1");
    let mut source = on(&two.from);
    two.from.run(0, "CLIENT KILL TYPE normal");
    assert!(source.size().is_err());
    source.renew().unwrap();
    assert_eq!(source.size(), Ok(1));
}

/// A key an app told to stay, or to go later, is the app's.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_key_whose_time_an_app_changed_isnt_taken_away() {
    let two = two();
    for n in 0..1_000 {
        two.from.run(0, &format!("SET key{n} {n} EX 5000"));
    }
    let asked = Cell::new(0);
    let kept = RefCell::new(Vec::new());
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() < 4 {
            return Ok(());
        }
        let mut app = two.to.open();
        let mut random = || app.ask(&[b"RANDOMKEY"]).unwrap().bytes().unwrap();
        let first = random();
        let second = std::iter::repeat_with(random)
            .find(|k| *k != first)
            .unwrap();
        app.ask(&[b"PERSIST", &first]).unwrap();
        app.ask(&[b"EXPIRE", &second, b"9000"]).unwrap();
        *kept.borrow_mut() = vec![first, second];
        Err("you stopped it".to_owned())
    };
    let (mut source, mut dest) = (on(&two.from), on(&two.to));
    let failure = Copy::load(&mut source, &mut dest, 1, &stop, &mut |_, _, _| {}).unwrap_err();
    assert!(failure.left);
    assert_eq!(two.to.run(0, "DBSIZE")[0], Reply::Number(2));
    for key in kept.borrow().iter() {
        let key = String::from_utf8(key.clone()).unwrap();
        assert_eq!(two.to.run(0, &format!("EXISTS {key}"))[0], Reply::Number(1));
    }
}
