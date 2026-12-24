//! `kiln updates install` ([ADR 0096]): a newer Kiln, downloaded from its GitHub release,
//! checked against Kiln's own key, and handed to its setup.
//!
//! The signature is what decides. It covers the setup's bytes and, in its trusted comment, the
//! file's name and version, so an older or renamed setup can't be passed off as a newer one,
//! whatever GitHub's answer or the download says. No address is taken from an answer: only the
//! version, from which Kiln builds the addresses itself.
//!
//! [ADR 0096]: ../../../docs/adr/0096-in-app-updates.md

use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine as _;
use kiln_fetch::{Expected, Fetcher};
use minisign_verify::{PublicKey, Signature};

/// The public half of the key that signs Kiln's releases. CI's installer check builds with a
/// key of its own (`KILN_UPDATE_KEY`, at build time only); `release.ps1` refuses that for a tag.
const KEY: &str = match option_env!("KILN_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSkrrXvWsSUZ8oTivnULi6ydHSfPR6iC8DG5o9rHBzqYXtLITF7zHv/",
};

const DOWNLOADS: &str = "https://github.com/sameedkun/kiln/releases/download";

/// Signatures and checksum files are a few hundred bytes.
const SMALL: u64 = 64 * 1024;

/// `v0.1.3` or `0.1.3` as `0.1.3`; nothing else, since it goes into an address and a file name.
fn plain_version(tag: &str) -> Result<String, String> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let parts: Vec<&str> = version.split('.').collect();
    let number = |p: &&str| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit());
    if parts.len() == 3 && parts.iter().all(number) {
        Ok(version.to_owned())
    } else {
        Err(format!(
            "the newest release is called {tag:?}, which isn't a version Kiln can install"
        ))
    }
}

fn setup_name(version: &str) -> String {
    format!("Kiln_{version}_x64-setup.exe")
}

/// Whether this Kiln was put here by its setup, so the setup can replace it. A build in
/// `target` has no uninstaller beside it.
pub fn installed() -> bool {
    cfg!(windows)
        && std::env::current_exe().is_ok_and(|me| me.with_file_name("uninstall.exe").is_file())
}

/// Checks that `setup` is Kiln `version`, signed with `key`. `signature` is what Tauri's
/// signer writes: a minisign signature, in base64.
fn verify(setup: &Path, signature: &str, key: &str, version: &str) -> Result<(), String> {
    let refuse = |why: String| {
        format!("this isn't an update signed by Kiln, so it was not installed: {why}")
    };
    let text = base64::engine::general_purpose::STANDARD
        .decode(signature.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| refuse("its signature can't be read".into()))?;
    let signature = Signature::decode(&text).map_err(|e| refuse(e.to_string()))?;
    let key = PublicKey::from_base64(key).map_err(|e| format!("Kiln's own update key: {e}"))?;
    let bytes =
        std::fs::read(setup).map_err(|e| format!("cannot read {}: {e}", setup.display()))?;
    // Checks the bytes and the trusted comment.
    key.verify(&bytes, &signature, false)
        .map_err(|e| refuse(e.to_string()))?;
    let said = |name: &str| {
        signature
            .trusted_comment()
            .split('\t')
            .find_map(|part| part.strip_prefix(name)?.strip_prefix(':'))
            .map(str::to_owned)
    };
    if said("file") != Some(setup_name(version)) || said("version").as_deref() != Some(version) {
        return Err(refuse(format!(
            "it was signed as {}, not as Kiln {version}",
            said("file").unwrap_or_else(|| "something else".into())
        )));
    }
    Ok(())
}

/// Older setups in the download cache, which nothing needs again.
fn forget_other_setups(cache: &Path, keep: &str) {
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != keep && name.starts_with("Kiln_") && name.contains("_x64-setup.exe") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Downloads Kiln `version` from under `base` and checks it with `key`; the setup's path.
fn download(fetcher: &Fetcher, base: &str, version: &str, key: &str) -> Result<PathBuf, String> {
    let name = setup_name(version);
    let url = format!("{base}/v{version}/{name}");
    // The small ones first: a release without a signature isn't worth the download.
    let signature = fetcher
        .get_text(&format!("{url}.sig"), SMALL)
        .map_err(|e| format!("Kiln {version} has no signature to check: {e}"))?;
    let sums = fetcher
        .get_text(&format!("{url}.sha256"), SMALL)
        .map_err(|e| e.to_string())?;
    let expected = Expected::sha256(sums.split_whitespace().next().unwrap_or_default())
        .map_err(|e| format!("the release's checksum file: {e}"))?;
    forget_other_setups(fetcher.cache_dir(), &name);
    let label = format!("Downloading Kiln {version}");
    let setup = fetcher
        .fetch(
            &url,
            &name,
            &expected,
            &mut crate::php::progress_printer(&label),
        )
        .map_err(|e| e.to_string())?;
    if let Err(why) = verify(&setup, &signature, key, version) {
        let _ = std::fs::remove_file(&setup);
        return Err(why);
    }
    Ok(setup)
}

/// The one setup in `folder`, checked against the signature beside it, and its version.
fn from_folder(folder: &Path, key: &str) -> Result<(PathBuf, String), String> {
    let mut found = Vec::new();
    let entries =
        std::fs::read_dir(folder).map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(version) = name
            .strip_prefix("Kiln_")
            .and_then(|n| n.strip_suffix("_x64-setup.exe"))
        {
            found.push((entry.path(), plain_version(version)?));
        }
    }
    let [(setup, version)] = found.as_slice() else {
        return Err(format!(
            "{} should have one Kiln setup in it; it has {}",
            folder.display(),
            found.len()
        ));
    };
    let mut sig = setup.clone().into_os_string();
    sig.push(".sig");
    let signature = std::fs::read_to_string(&sig)
        .map_err(|e| format!("cannot read {}: {e}", Path::new(&sig).display()))?;
    verify(setup, &signature, key, version)?;
    Ok((setup.clone(), version.clone()))
}

/// Starts the setup on its own: it outlives `kiln` and `kilnd`, which it stops first. `/P`
/// shows its progress and asks nothing, `/UPDATE` leaves shortcuts as they are, `/R` opens
/// Kiln again.
fn start_setup(setup: &Path) -> Result<(), String> {
    let mut command = Command::new(setup);
    command
        .args(["/P", "/UPDATE", "/R"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(folder) = setup.parent() {
        // Not a folder inside the one it replaces.
        command.current_dir(folder);
    }
    kiln_sys::background::spawn_background(&mut command)
        .map(drop)
        .map_err(|e| {
            format!(
                "Windows didn't start the setup ({e}). Nothing was changed. You can run it yourself: {}",
                setup.display()
            )
        })
}

/// `kiln updates install [--from <folder>] [--yes]`.
pub fn install(from: Option<&Path>, yes: bool) -> Result<(), String> {
    if !installed() {
        return Err(
            "this Kiln wasn't installed with its setup, so it can't update itself. Get the newest from https://github.com/sameedkun/kiln/releases"
                .into(),
        );
    }
    let current = env!("CARGO_PKG_VERSION");
    let (setup, version) = if let Some(folder) = from {
        let (setup, version) = from_folder(folder, KEY)?;
        (Some(setup), version)
    } else {
        let tag = crate::updates::kiln_latest()?.ok_or("Kiln has no release yet")?;
        (None, plain_version(&tag)?)
    };
    if !crate::updates::is_newer(&version, current) {
        say!("Kiln {current} is installed, and {version} isn't newer: nothing to do.");
        return Ok(());
    }
    say!(
        "Kiln {version} replaces {current}. Your sites and services stop while it installs, for a minute or so, and start again after. Your data and settings stay."
    );
    if !yes && !crate::apply::confirm("Update Kiln now?") {
        say!("Nothing was changed.");
        return Ok(());
    }
    let setup = match setup {
        Some(setup) => setup,
        None => download(&crate::php::fetcher()?, DOWNLOADS, &version, KEY)?,
    };
    say!("Kiln {version} is signed by Kiln's key. Starting its setup.");
    start_setup(&setup)?;
    say!("The setup closes Kiln, installs {version} and opens it again.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    // A file signed by `tauri signer sign --app-version 9.9.9`, with a key made for this test.
    const TEST_KEY: &str = "RWQO2aRmV9G0mAIerJjkm1tItGEOm2VIOwo9bUMmx0e2V8CNVV6cgOq6";
    const TEST_FILE: &[u8] = b"not a setup";
    const TEST_SIG: &str = "untrusted comment: signature from tauri secret key
RUQO2aRmV9G0mD8tOdqyaLYpkC+ODc7rWGpL4i5+BLh6g1XAtKB19W2w+RIEYAWregitXK9wwKK+eSyjtFdhGlQT6pq+yKgBoQM=
trusted comment: timestamp:1798105976\tfile:Kiln_9.9.9_x64-setup.exe\tversion:9.9.9
vVPgP3Xeef5k9hiiB51fvmI5BG98X5XT5EOo1a16ncjCRX4iGmL0mIam0ojWbJrk0DTX8ZrCqLewE/WMui8VCA==
";

    fn encoded(sig: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(sig)
    }

    #[test]
    fn a_signed_setup_is_accepted_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let setup = dir.path().join(setup_name("9.9.9"));
        std::fs::write(&setup, TEST_FILE).unwrap();
        let sig = encoded(TEST_SIG);
        verify(&setup, &sig, TEST_KEY, "9.9.9").unwrap();

        // Another key: Kiln's own.
        assert!(verify(&setup, &sig, KEY, "9.9.9").is_err());
        // Passed off as another version, or the comment edited to match.
        let error = verify(&setup, &sig, TEST_KEY, "10.0.0").unwrap_err();
        assert!(error.contains("Kiln_9.9.9_x64-setup.exe"), "{error}");
        let edited = encoded(&TEST_SIG.replace("9.9.9", "10.0.0"));
        assert!(verify(&setup, &edited, TEST_KEY, "10.0.0").is_err());
        // One byte more.
        std::fs::write(&setup, b"not a setup!").unwrap();
        assert!(verify(&setup, &sig, TEST_KEY, "9.9.9").is_err());
        assert!(verify(&setup, "nonsense", TEST_KEY, "9.9.9").is_err());
    }

    #[test]
    fn kilns_own_key_can_be_read() {
        PublicKey::from_base64(KEY).unwrap();
    }

    #[test]
    fn only_plain_versions_go_into_an_address() {
        assert_eq!(plain_version("v0.1.3").unwrap(), "0.1.3");
        assert_eq!(plain_version("1.20.300").unwrap(), "1.20.300");
        for bad in ["", "v1", "1.2", "1.2.3-rc1", "1.2.3/../x", "v1.2.x", "1..3"] {
            assert!(plain_version(bad).is_err(), "{bad}");
        }
    }

    /// Answers `count` requests from `files` by the address's last part, and gives the paths asked.
    fn serve(
        files: Vec<(String, Vec<u8>)>,
        count: usize,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for _ in 0..count {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap();
                let path = head.split(' ').nth(1).unwrap().to_owned();
                let body = files
                    .iter()
                    .find(|(name, _)| path.ends_with(&format!("/{name}")));
                let (status, body) =
                    body.map_or(("404 Not Found", &[][..]), |(_, b)| ("200 OK", b));
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(body).unwrap();
                asked.push(path);
            }
            asked
        });
        (base, server)
    }

    fn release(setup: &[u8]) -> Vec<(String, Vec<u8>)> {
        let name = setup_name("9.9.9");
        let mut digest = String::new();
        for byte in <sha2::Sha256 as sha2::Digest>::digest(setup) {
            std::fmt::Write::write_fmt(&mut digest, format_args!("{byte:02x}")).unwrap();
        }
        vec![
            (name.clone(), setup.to_vec()),
            (
                format!("{name}.sha256"),
                format!("{digest}  {name}\n").into_bytes(),
            ),
            (format!("{name}.sig"), encoded(TEST_SIG).into_bytes()),
        ]
    }

    #[test]
    fn a_release_is_downloaded_checked_and_kept_alone() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join(setup_name("0.1.2"));
        std::fs::write(&old, b"old").unwrap();
        let (base, server) = serve(release(TEST_FILE), 3);
        let fetcher = Fetcher::insecure_for_tests(dir.path().to_owned());
        let setup = download(&fetcher, &base, "9.9.9", TEST_KEY).unwrap();
        assert_eq!(std::fs::read(&setup).unwrap(), TEST_FILE);
        assert!(!old.exists());
        let asked = server.join().unwrap();
        assert!(
            asked
                .iter()
                .all(|p| p.starts_with("/v9.9.9/Kiln_9.9.9_x64-setup.exe")),
            "{asked:?}"
        );
    }

    #[test]
    fn a_replaced_setup_with_a_matching_checksum_is_refused_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(release(b"something else"), 3);
        let fetcher = Fetcher::insecure_for_tests(dir.path().to_owned());
        let error = download(&fetcher, &base, "9.9.9", TEST_KEY).unwrap_err();
        assert!(error.contains("isn't an update signed by Kiln"), "{error}");
        assert!(!dir.path().join(setup_name("9.9.9")).exists());
        server.join().unwrap();
    }

    #[test]
    fn a_folder_needs_one_setup_and_its_signature() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            from_folder(dir.path(), TEST_KEY)
                .unwrap_err()
                .contains("it has 0")
        );
        let setup = dir.path().join(setup_name("9.9.9"));
        std::fs::write(&setup, TEST_FILE).unwrap();
        assert!(
            from_folder(dir.path(), TEST_KEY)
                .unwrap_err()
                .contains(".sig")
        );
        let sig = dir.path().join(format!("{}.sig", setup_name("9.9.9")));
        std::fs::write(sig, encoded(TEST_SIG)).unwrap();
        assert_eq!(
            from_folder(dir.path(), TEST_KEY).unwrap(),
            (setup, "9.9.9".to_owned())
        );
    }
}
