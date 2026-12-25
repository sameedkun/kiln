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

/// What `setting`'s line that counts says: the last one, as PHP reads it.
fn last_value<'a>(ini: &'a str, setting: &str) -> Option<&'a str> {
    ini.lines()
        .filter_map(|line| {
            let (key, value) = line.trim_start().split_once('=')?;
            (key.trim() == setting).then(|| {
                let value = value.trim();
                let quoted = |quote: char| {
                    let (inside, _) = value.strip_prefix(quote)?.split_once(quote)?;
                    Some(inside)
                };
                match quoted('"').or_else(|| quoted('\'')) {
                    Some(inside) => inside,
                    None => value.split(';').next().unwrap_or_default().trim(),
                }
            })
        })
        .next_back()
        .filter(|v| !v.is_empty())
}

/// The recording workers' `php.ini`: PHP's own, then the recorder and the folder it writes to. A
/// file the user's own `php.ini` loads first is loaded after it, and where that limits the folders PHP
/// may read (`open_basedir`), the recorder's are among them.
#[must_use]
pub fn record_ini(base: &str, recorder: &Path, folder: &Path) -> String {
    let then = last_value(base, "auto_prepend_file")
        .filter(|file| *file != "none")
        .map(|file| format!("kiln.prepend={}\n", quoted(Path::new(file))))
        .unwrap_or_default();
    let allowed = last_value(base, "open_basedir")
        .map(|folders| {
            let more = [Some(recorder), Some(folder)].into_iter().flatten();
            let more: Vec<String> = more
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            format!("open_basedir=\"{folders};{}\"\n", more.join(";"))
        })
        .unwrap_or_default();
    format!(
        "{}\n\n; Kiln's recorder (ADR 0105): these workers serve only the sites being recorded.\n[PHP]\nauto_prepend_file={}\nkiln.record={}\n{allowed}{then}",
        base.trim_end(),
        quoted(recorder),
        quoted(folder),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PHP 7.4 has to read it: a word of 8.0 is an error on every page of the site (ADR 0105).
    #[test]
    fn the_recorder_is_written_for_the_oldest_php() {
        for newer in [
            "?->",
            "catch (\\Throwable)",
            "str_starts_with(",
            "str_contains(",
            "match (",
            "mixed ",
        ] {
            assert!(!RECORDER.contains(newer), "{newer}");
        }
        // Not every PHP has it.
        assert!(!RECORDER.contains("mb_"));
        // A loader that takes itself off the list makes PHP pass over the next one: Composer's (I-152).
        assert!(!RECORDER.contains("spl_autoload_unregister"));
    }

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
            ("auto_prepend_file = 'C:/x.php'", "C:/x.php"),
            (
                "auto_prepend_file=old.php\nauto_prepend_file=p.php",
                "p.php",
            ),
        ] {
            let ini = record_ini(line, recorder, folder);
            assert!(ini.contains(&format!("kiln.prepend=\"{file}\"\n")), "{ini}");
        }
        let limited = record_ini("open_basedir=\"C:/code;C:/tmp\"\n", recorder, folder);
        assert!(
            limited.contains("open_basedir=\"C:/code;C:/tmp;C:/k/record.php;C:/k/requests\"\n"),
            "{limited}"
        );
        assert!(!plain.contains("open_basedir"));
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
