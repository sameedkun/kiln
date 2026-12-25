//! Recording what a site's requests do ([ADR 0105]): the file PHP loads before the site's own code,
//! and the `php.ini` of the workers that load it.
//!
//! [ADR 0105]: ../../../docs/adr/0105-queries-per-request.md

use std::path::Path;

/// `record.php`: listens to Laravel's events, and writes one line per request.
pub const RECORDER: &str = include_str!("record.php");

/// A path as `php.ini` takes it in quotes.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "/"))
}

/// What an `auto_prepend_file` line that counts names: the last one, as PHP reads it.
fn prepended(ini: &str) -> Option<&str> {
    ini.lines()
        .filter_map(|line| {
            let (key, value) = line.trim_start().split_once('=')?;
            (key.trim() == "auto_prepend_file").then(|| {
                let value = value.trim();
                match value.strip_prefix('"').and_then(|v| v.split_once('"')) {
                    Some((inside, _)) => inside,
                    None => value.split(';').next().unwrap_or_default().trim(),
                }
            })
        })
        .next_back()
        .filter(|v| !v.is_empty() && *v != "none")
}

/// The recording workers' `php.ini`: PHP's own, then the recorder and the folder it writes to. A
/// file the user's own `php.ini` loads first is loaded after it.
#[must_use]
pub fn record_ini(base: &str, recorder: &Path, folder: &Path) -> String {
    let then = prepended(base)
        .map(|file| format!("kiln.prepend={}\n", quoted(Path::new(file))))
        .unwrap_or_default();
    format!(
        "{}\n\n; Kiln's recorder (ADR 0105): these workers serve only the sites being recorded.\n[PHP]\nauto_prepend_file={}\nkiln.record={}\n{then}",
        base.trim_end(),
        quoted(recorder),
        quoted(folder),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recorder_comes_after_php_inis_own_settings_and_keeps_its_file() {
        let (recorder, folder) = (Path::new(r"C:\k\record.php"), Path::new(r"C:\k\requests"));
        let plain = record_ini(
            "memory_limit=1G\n;auto_prepend_file=x.php\n",
            recorder,
            folder,
        );
        assert!(plain.starts_with("memory_limit=1G\n"));
        assert!(plain.contains("auto_prepend_file=\"C:/k/record.php\"\n"));
        assert!(plain.contains("kiln.record=\"C:/k/requests\"\n"));
        assert!(!plain.contains("kiln.prepend"));
        for (line, file) in [
            (
                "auto_prepend_file=\"C:\\my dir\\p.php\" ; mine",
                "C:/my dir/p.php",
            ),
            ("auto_prepend_file = p.php ; mine", "p.php"),
            (
                "auto_prepend_file=old.php\nauto_prepend_file=p.php",
                "p.php",
            ),
        ] {
            let ini = record_ini(line, recorder, folder);
            assert!(ini.contains(&format!("kiln.prepend=\"{file}\"\n")), "{ini}");
        }
        for none in [
            "auto_prepend_file=",
            "auto_prepend_file=none",
            "auto_prepend_file=\"\"",
        ] {
            assert!(
                !record_ini(none, recorder, folder).contains("kiln.prepend"),
                "{none}"
            );
        }
    }
}
