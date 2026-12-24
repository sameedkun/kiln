//! `kiln updates` ([ADR 0064]): PHP patch releases for the versions Kiln has installed, and,
//! only when the user turned it on or asks now, a newer Kiln on GitHub. Installing it is
//! `self_update` ([ADR 0096]).
//!
//! [ADR 0064]: ../../../docs/adr/0064-updates.md
//! [ADR 0096]: ../../../docs/adr/0096-in-app-updates.md

use serde_json::json;

/// `on` when Kiln may ask GitHub for its newest release; off (unset) by default.
pub const CHECK_KILN_KEY: &str = "updates.check_kiln";

/// Kiln's releases on GitHub. Only read when [`CHECK_KILN_KEY`] is on, or when the user asks.
/// The page's address, not GitHub's API, which answers 60 questions an hour for everyone behind
/// one internet address: an office or a mobile network uses them up.
const LATEST_URL: &str = "https://github.com/sameedkun/kiln/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/sameedkun/kiln/releases";

/// A version's numbers, for comparing: `v1.2.10` and `1.2.10` are `[1, 2, 10]`.
#[must_use]
pub fn numbers(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map_while(|p| p.parse().ok())
        .collect()
}

/// Whether `latest` is newer than `current`.
#[must_use]
pub fn is_newer(latest: &str, current: &str) -> bool {
    numbers(latest) > numbers(current)
}

/// Whether Kiln may check GitHub.
pub fn check_kiln(store: &kiln_state::StateStore) -> bool {
    store
        .setting(CHECK_KILN_KEY)
        .ok()
        .flatten()
        .is_some_and(|v| v == "on")
}

/// The newest PHP patch for each installed version of Kiln's own: (installed, newest).
fn php_updates() -> Result<Vec<(String, String)>, String> {
    if !cfg!(windows) {
        return Ok(Vec::new());
    }
    let store = crate::web::open_store()?;
    let installed = store.php_versions().map_err(|e| e.to_string())?;
    let releases = crate::php::releases(&crate::php::fetcher()?)?;
    Ok(installed
        .iter()
        .filter(|r| r.archive != kiln_php::linux::SYSTEM_ARCHIVE)
        .filter_map(|r| {
            let minor: String = r.version.split('.').take(2).collect::<Vec<_>>().join(".");
            let newest = releases.iter().find(|n| n.minor == minor)?;
            Some((r.version.clone(), newest.version.clone()))
        })
        .collect())
}

/// The tag in the address GitHub's "latest release" leads to; `None` for the list of releases,
/// where it leads while there is none.
fn tag_of(url: &str) -> Option<String> {
    let (_, tag) = url.split_once("/releases/tag/")?;
    (!tag.is_empty()).then(|| tag.to_owned())
}

/// Kiln's newest release on GitHub: `Ok(None)` when there is none yet.
pub fn kiln_latest() -> Result<Option<String>, String> {
    crate::php::fetcher()?
        .final_url(LATEST_URL)
        .map(|url| tag_of(&url))
        .map_err(|e| e.to_string())
}

/// What Kiln knows of a newer Kiln, for the app.
fn kiln_json(checking: bool, latest: &Result<Option<String>, String>) -> serde_json::Value {
    let current = env!("CARGO_PKG_VERSION");
    let (latest, error) = match latest {
        Ok(v) => (v.as_deref(), None),
        Err(e) => (None, Some(e)),
    };
    json!({
        "version": current,
        "checking": checking,
        "latest": latest,
        "update": latest.is_some_and(|l| is_newer(l, current)),
        "can_install": crate::self_update::installed(),
        "error": error,
        "page": RELEASES_PAGE,
    })
}

fn say_kiln(latest: &Result<Option<String>, String>) {
    let current = env!("CARGO_PKG_VERSION");
    match latest {
        Ok(Some(latest)) if is_newer(latest, current) => {
            let latest = latest.trim_start_matches('v');
            if crate::self_update::installed() {
                say!("Kiln {latest} is out (this is {current}): `kiln updates install`.");
            } else {
                say!("Kiln {latest} is out (this is {current}): {RELEASES_PAGE}");
            }
        }
        Ok(_) => say!("Kiln {current} is the newest."),
        Err(e) => say!("Couldn't ask GitHub for Kiln's newest release: {e}"),
    }
}

/// `kiln updates check` asks GitHub once, now, whatever the setting says; `kiln updates kiln`
/// (the app's own read) only when checking is on.
pub fn kiln(now: bool) -> Result<(), String> {
    let checking = check_kiln(&crate::web::open_store()?);
    let latest = if checking || now {
        kiln_latest()
    } else {
        Ok(None)
    };
    if crate::out::json() {
        crate::out::data(json!({ "kiln": kiln_json(checking, &latest) }));
    } else if checking || now {
        say_kiln(&latest);
    } else {
        say!("Kiln isn't checking for a new version: `kiln updates check` does it once.");
    }
    Ok(())
}

/// `kiln updates`: what can be updated. PHP's index is read every time; GitHub only when
/// checking for Kiln is on.
pub fn updates() -> Result<(), String> {
    let store = crate::web::open_store()?;
    let php = php_updates()?;
    let checking = check_kiln(&store);
    // The app's PHP page reads this after every change, and wants only PHP: a newer Kiln has a
    // read of its own there (`kiln` below), asked twice a day (ADR 0096 §1).
    let latest = if checking && !crate::out::json() {
        kiln_latest()
    } else {
        Ok(None)
    };
    if crate::out::json() {
        crate::out::data(json!({
            "php": php.iter().map(|(installed, newest)| json!({
                "version": installed,
                "newest": newest,
                "update": is_newer(newest, installed),
            })).collect::<Vec<_>>(),
            "kiln": kiln_json(checking, &latest),
        }));
        return Ok(());
    }
    let mut any = false;
    for (installed, newest) in &php {
        if is_newer(newest, installed) {
            any = true;
            let minor: String = installed.split('.').take(2).collect::<Vec<_>>().join(".");
            say!("PHP {installed} → {newest}: `kiln php update {minor}`.");
        }
    }
    if !any {
        say!("Kiln's PHP is up to date.");
    }
    if checking {
        say_kiln(&latest);
    } else {
        say!(
            "Kiln itself isn't checked: `kiln updates check` asks GitHub once, and `kiln updates check-kiln on` lets Kiln do it by itself."
        );
    }
    Ok(())
}

/// `kiln updates check-kiln on|off`.
pub fn set_check_kiln(on: bool) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    store
        .set_setting(CHECK_KILN_KEY, if on { "on" } else { "off" })
        .map_err(|e| e.to_string())?;
    if on {
        say!(
            "Kiln asks GitHub for its newest release when the app starts and twice a day. It sends nothing about you or this PC."
        );
    } else {
        say!("Kiln doesn't ask GitHub for new releases.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(is_newer("8.4.28", "8.4.27"));
        assert!(is_newer("8.4.100", "8.4.99"));
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(!is_newer("8.4.27", "8.4.27"));
        assert!(!is_newer("v0.1.0", "0.2.0"));
        assert_eq!(numbers("1.2.3-rc1"), [1, 2, 3]);
    }

    #[test]
    fn the_newest_release_is_read_from_where_its_address_leads() {
        let page = "https://github.com/sameedkun/kiln/releases";
        assert_eq!(
            tag_of(&format!("{page}/tag/v0.1.3")).as_deref(),
            Some("v0.1.3")
        );
        assert_eq!(tag_of(page), None);
    }
}
