//! `kiln migrate databases` between Redis servers ([ADR 0113]): each of Redis's numbered databases
//! is a database, called by its number. The keys go over one connection to each server, so nothing
//! is written to the disk on the way.
//!
//! Two things are unlike the SQL servers', as a number isn't an identity and 0 is what every app
//! uses: a database with anything in it is never copied into, and a copy that was cut off is gone
//! on with, not made again. Nothing in the destination is ever emptied.
//!
//! [ADR 0113]: ../../../docs/adr/0113-redis-mongodb-and-sqlite.md

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kiln_migrate::plan::{Database, Fit, Target};
use kiln_services::InstanceDirs;
pub use kiln_services::redis_copy::Server;
use kiln_services::redis_copy::{Copied, Copy, Facts, Step};
use kiln_state::ServiceRecord;

use crate::migrate::{Item, Note, Outcome, What};

/// A connection to the server of `record`, logged in.
///
/// # Errors
/// It doesn't answer Kiln, in words that name it.
pub fn open(record: &ServiceRecord, dirs: &InstanceDirs) -> Result<Server, String> {
    let port = *record
        .ports
        .values()
        .next()
        .ok_or_else(|| format!("{} has no port", record.name))?;
    let (user, password) = dirs
        .auth
        .as_ref()
        .map_or(("", ""), |a| (a.user.as_str(), a.password.as_str()));
    Server::open(port, user, password)
        .map_err(|e| format!("{} doesn't answer Kiln: {e}", record.name))
}

pub fn name_of(server: &Server) -> String {
    let kind = if server.is_valkey { "Valkey" } else { "Redis" };
    format!("{kind} {}", server.version)
}

/// The number a database of Redis is called by.
fn number(name: &str) -> Result<u32, String> {
    name.parse()
        .ok()
        .filter(|n: &u32| n.to_string() == name)
        .ok_or_else(|| format!("{name} isn't one of Redis's databases, which are numbers from 0"))
}

/// What is known of each database before a key is copied.
pub fn plan(
    (source, dest): (&mut Server, &mut Server),
    (from, to): (&str, &str),
    names: &[String],
    rename: &BTreeMap<String, String>,
    dir: &Path,
) -> Result<Vec<Item>, String> {
    let there: Vec<String> = source
        .databases()?
        .into_iter()
        .map(|(n, _)| n.to_string())
        .collect();
    for name in names.iter().chain(rename.keys()) {
        number(name)?;
        if !there.contains(name) {
            return Err(format!("{from} has nothing in its database {name}"));
        }
    }
    let wanted = if names.is_empty() { &there } else { names };
    let mut given = BTreeSet::new();
    let mut items = Vec::new();
    for name in wanted {
        let target_name = rename.get(name).unwrap_or(name).to_owned();
        source.select(number(name)?)?;
        let facts = source.facts()?;
        let mut fit = Fit {
            blockers: refusals(&facts, dest, to),
            notes: Vec::new(),
        };
        let ready = Note::begun(dir, to, &target_name)
            .and_then(|noted| into(source, dest, &target_name, noted, to));
        let target = match ready {
            Ok(target) => target,
            Err(why) => {
                fit.blockers.push(why);
                Target::Taken
            }
        };
        if target == Target::Unfinished {
            fit.notes.push(
                "goes on with Kiln's own copy that never finished; what is there stays".into(),
            );
        }
        if fit.blockers.is_empty() && !given.insert(target_name.clone()) {
            fit.blockers.push(format!(
                "another of these is to go into {target_name} too: copy it into another number (--as {name}=<number>)"
            ));
        }
        items.push(Item {
            database: Database {
                name: name.clone(),
                bytes: facts.bytes,
                ..Database::default()
            },
            defaults: kiln_services::copy::Defaults::default(),
            what: What::Keys(facts.keys),
            to: target_name,
            target,
            fit,
        });
    }
    Ok(items)
}

/// Why the keys of a database can't go to `dest`.
fn refusals(facts: &Facts, dest: &mut Server, to: &str) -> Vec<String> {
    let mut why: Vec<String> = facts
        .unknown
        .iter()
        .map(|(kind, n)| {
            format!(
                "it has {n} key(s) of the kind {kind}, which Kiln can't compare, so it isn't copied"
            )
        })
        .collect();
    // Asked with a value of the source, which makes no key: a newer Redis writes what an older one
    // refuses to read.
    if let Some(sample) = &facts.sample
        && let Err(e) = dest.takes(sample)
    {
        why.push(format!(
            "{to} doesn't read what this server writes, as an older Redis doesn't a newer one's ({e})"
        ));
    }
    why
}

/// Whether `name` on the destination can be copied into, which then is the database it is in.
fn into(
    source: &mut Server,
    dest: &mut Server,
    name: &str,
    noted: bool,
    to: &str,
) -> Result<Target, String> {
    let other = "copy it into another number (--as <database>=<number>)";
    dest.select(number(name)?)
        .map_err(|e| format!("{to} has no database {name}: {e}"))?;
    let keys = dest.size()?;
    if keys == 0 {
        return Ok(Target::Free);
    }
    if !noted {
        return Err(format!(
            "{to} has {keys} key(s) in its database {name}, which Kiln won't mix with others: {other}, or empty that one first"
        ));
    }
    // A copy of Kiln's was cut off there. Going on is only safe while each key there is the
    // original's, with its value: a number says nothing about whose keys it has.
    match dest.not_in(source)? {
        0 => Ok(Target::Unfinished),
        n => Err(format!(
            "a copy into the database {name} of {to} never finished, and {n} key(s) are there now that the original hasn't, or has with another value: something else may use it. {other}, or empty that one first"
        )),
    }
}

/// Copies one database, whose numbers `item` has, over connections of its own: what broke one, or a
/// server that closes those that are idle, is no matter to the next.
pub fn copy(
    (source, dest): (&mut Server, &mut Server),
    item: &Item,
    (to, dir): (&str, &Path),
) -> Result<Outcome, String> {
    source.renew()?;
    dest.renew()?;
    let note = Note::take(dir, to, &item.to)?;
    // Asked again now that the note is held: what was put there since the plan isn't mixed with.
    let unfinished = item.target == Target::Unfinished;
    let ready = number(&item.database.name)
        .and_then(|n| source.select(n))
        .and_then(|()| into(source, dest, &item.to, unfinished, to));
    if let Err(why) = ready {
        // Nothing was made: a note would call the next thing there a copy of Kiln's.
        if !unfinished {
            note.done();
        }
        return Err(why);
    }

    let (loading, checking) = (
        format!("Loading {}", item.to),
        format!("Checking {}", item.to),
    );
    let json = crate::out::json();
    let mut load_shown = crate::php::progress_printer(&loading);
    let mut check_shown = crate::php::progress_printer(&checking);
    let mut progress = |step, done, total: u64| {
        if json {
            match step {
                Step::Loading => load_shown(done, Some(total.max(1))),
                Step::Checking => check_shown(done, Some(total.max(1))),
            }
        }
    };
    item.begins("loading", &loading);
    let mut copy = match Copy::load(
        source,
        dest,
        item.database.bytes,
        &crate::stop::check,
        &mut progress,
    ) {
        Ok(copy) => copy,
        Err(failure) if failure.left => {
            // The note stays: what is there is known to be a part.
            return Err(format!(
                "{}\nA part of it is left in the database {} of {to}. Copying it again goes on from there.",
                failure.why, item.to
            ));
        }
        Err(failure) => {
            note.done();
            return Err(format!("{}\nNothing of it was kept on {to}.", failure.why));
        }
    };
    // From here on every key is through, whatever the comparison says.
    note.done();
    item.begins("checking", &checking);
    let checked = copy
        .settle(source, &crate::stop::check)
        .and_then(|()| copy.check(dest, &crate::stop::check, &mut progress));
    Ok(match checked {
        Ok(copied) => outcome(copied),
        Err(e) => Outcome::Different(
            vec![format!("it wasn't compared with the original: {e}")],
            None,
        ),
    })
}

fn outcome(copied: Copied) -> Outcome {
    if copied.differences.is_empty() {
        Outcome::Verified(vec![("keys", copied.same), ("expired", copied.expired)])
    } else {
        Outcome::Different(copied.differences, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_called_by_its_number_and_nothing_else() {
        assert_eq!(number("0"), Ok(0));
        assert_eq!(number("15"), Ok(15));
        for not in ["", "00", "+1", "-1", "shop", "1 ", "99999999999"] {
            assert!(number(not).is_err(), "{not}");
        }
    }
}
