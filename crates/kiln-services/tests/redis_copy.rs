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
