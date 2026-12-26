//! `php.ini` for an installed runtime ([ADR 0013] §11): the bundled `php.ini-development`, plus
//! a Kiln section that sets `extension_dir` and enables the extensions most frameworks need.
//!
//! [ADR 0013]: ../../../docs/adr/0013-downloads-and-php-runtimes.md

use std::fmt::Write as _;

/// Extensions enabled when the build ships them (`ext/php_<name>.dll`).
pub const DEFAULT_EXTENSIONS: &[&str] = &[
    "curl",
    "fileinfo",
    "gd",
    "intl",
    "mbstring",
    "exif",
    // WordPress refuses to run without it (I-62).
    "mysqli",
    "openssl",
    "pdo_mysql",
    "pdo_pgsql",
    "pdo_sqlite",
    "sqlite3",
    "sodium",
    "zip",
];

pub const KILN_MARKER: &str = "; ---- Kiln defaults (generated; edit freely) ----";

/// Limits for local development, the same on every platform. PHP's own development defaults
/// (30 s, 128 MB) are tight for Composer and for a first `WordPress` or Laravel request while
/// Windows Defender scans every file it loads (I-65). Later lines override earlier ones, so
/// these win over the bundled `php.ini-development`.
pub const LIMITS: &str = "memory_limit = 512M\n\
                          max_execution_time = 60\n\
                          upload_max_filesize = 64M\n\
                          post_max_size = 64M\n";

/// `OPcache`, a `zend_extension`: a file of its own up to PHP 8.4, built in since 8.5. A Laravel
/// page takes four times as long without it (I-155).
const OPCACHE: &str = "opcache";

/// Whether `ini` already enables `name` with an uncommented `extension=` or `zend_extension=` line.
fn enables(ini: &str, name: &str) -> bool {
    ini.lines().any(|line| {
        let line = line.trim();
        let line = line.strip_prefix("zend_").unwrap_or(line);
        let Some(value) = line.strip_prefix("extension") else {
            return false;
        };
        let Some(value) = value.trim_start().strip_prefix('=') else {
            return false;
        };
        let value = value.trim().trim_matches('"');
        value == name || value == format!("php_{name}.dll")
    })
}

/// `development_ini` with Kiln's section appended. `shipped(name)` says whether
/// `ext/php_<name>.dll` exists in this build. Returns the text and the extensions enabled.
pub fn render(
    development_ini: &str,
    shipped: impl Fn(&str) -> bool,
) -> (String, Vec<&'static str>) {
    let mut enabled = Vec::new();
    let mut text = development_ini.trim_end().to_owned();
    text.push_str("\n\n");
    text.push_str(KILN_MARKER);
    text.push_str("\nextension_dir = \"ext\"\n");
    text.push_str(LIMITS);
    for &name in DEFAULT_EXTENSIONS {
        if shipped(name) && !enables(development_ini, name) {
            let _ = writeln!(text, "extension={name}");
            enabled.push(name);
        }
    }
    if shipped(OPCACHE) && !enables(development_ini, OPCACHE) {
        let _ = writeln!(text, "zend_extension={OPCACHE}");
        enabled.push(OPCACHE);
    }
    (text, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "[PHP]\r\n;extension=curl\r\n;extension_dir = \"ext\"\r\nextension=mbstring\r\nmemory_limit = 128M\r\n";

    #[test]
    fn opcache_is_on_where_it_is_a_file_of_its_own() {
        let (ini, enabled) = render(";zend_extension=opcache\n", |_| true);
        assert!(ini.ends_with("\nzend_extension=opcache\n") && enabled.contains(&"opcache"));
        // Built in since 8.5, or on already.
        assert!(!render("", |n| n != "opcache").0.contains("opcache"));
        let (ini, _) = render("zend_extension=opcache\n", |_| true);
        assert_eq!(ini.matches("opcache").count(), 1);
    }

    #[test]
    fn appends_a_section_enabling_shipped_extensions_once() {
        let shipped = |name: &str| name != "intl";
        let (ini, enabled) = render(DEV, shipped);
        assert!(ini.starts_with("[PHP]\r\n;extension=curl"), "original kept");
        let section = ini.split(KILN_MARKER).nth(1).unwrap();
        assert!(section.starts_with("\nextension_dir = \"ext\"\n"));
        assert!(
            section.contains("max_execution_time = 60\n")
                && section.contains("memory_limit = 512M\n"),
            "Kiln's limits override the development defaults"
        );
        assert!(section.contains("extension=curl\n"));
        assert!(!section.contains("extension=intl"), "not shipped");
        assert!(
            !section.contains("extension=mbstring"),
            "already enabled upstream"
        );
        assert!(!enabled.contains(&"mbstring") && enabled.contains(&"zip"));
    }

    #[test]
    fn recognises_dll_style_lines() {
        assert!(enables("extension=php_curl.dll", "curl"));
        assert!(enables("extension = \"curl\"", "curl"));
        assert!(!enables(";extension=curl", "curl"));
        assert!(!enables("extension=curlx", "curl"));
    }
}
