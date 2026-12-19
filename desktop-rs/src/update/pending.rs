//! An update downloaded but not installed yet: the next launch offers to install it
//! ("Atualizar" or "Depois"). A marker next to the app's other files says which
//! installer and version, and its hash, so a stale or swapped file is never run.

use std::path::{Path, PathBuf};

use semver::Version;
use sha2::{Digest, Sha256};

const MARKER: &str = "pending-update.json";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Pending {
    version: String,
    installer: PathBuf,
    /// The installer's SHA-256, as GitHub listed it.
    sha256: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Remembers a downloaded installer that passed the hash check.
pub fn remember(folder: &Path, version: &str, installer: &Path, sha256: &[u8]) {
    let pending = Pending {
        version: version.to_owned(),
        installer: installer.to_owned(),
        sha256: hex(sha256),
    };
    let written = serde_json::to_vec(&pending)
        .map_err(anyhow::Error::from)
        .and_then(|bytes| Ok(std::fs::write(folder.join(MARKER), bytes)?));
    if let Err(error) = written {
        eprintln!("janja: não deu para guardar a atualização baixada: {error:#}");
    }
}

/// Whether the marker names an update worth installing now: newer than this build, and
/// `file_sha256` (the installer as it is on disk now, None if it's gone) still matches.
fn ready(pending: &Pending, current: &Version, file_sha256: Option<&[u8]>) -> bool {
    let newer = Version::parse(&pending.version).is_ok_and(|version| version > *current);
    newer && file_sha256.is_some_and(|hash| hex(hash) == pending.sha256)
}

fn sha256_of(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    Some(Sha256::digest(&bytes).to_vec())
}

/// The update waiting at startup, as its version and installer. The marker stays while it
/// is worth installing, so "Depois" asks again next launch; once this build is that
/// version (installed) or the file is gone or changed, the marker goes.
pub fn waiting(folder: &Path, current: &Version) -> Option<(String, PathBuf)> {
    let marker = folder.join(MARKER);
    let pending: Option<Pending> = serde_json::from_slice(&std::fs::read(&marker).ok()?).ok();
    match pending {
        Some(pending) if ready(&pending, current, sha256_of(&pending.installer).as_deref()) => {
            Some((pending.version, pending.installer))
        }
        _ => {
            let _ = std::fs::remove_file(&marker);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(version: &str, sha256: &[u8]) -> Pending {
        Pending {
            version: version.into(),
            installer: PathBuf::from("Janja-rs-Setup.exe"),
            sha256: hex(sha256),
        }
    }

    #[test]
    fn installs_a_newer_version_whose_file_still_matches() {
        let current = Version::new(1, 0, 9);
        assert!(ready(&pending("1.0.10", &[1, 2]), &current, Some(&[1, 2])));
    }

    #[test]
    fn skips_the_same_or_an_older_version() {
        let current = Version::new(1, 0, 10);
        assert!(!ready(&pending("1.0.10", &[1]), &current, Some(&[1])));
        assert!(!ready(&pending("1.0.9", &[1]), &current, Some(&[1])));
        assert!(!ready(&pending("nope", &[1]), &current, Some(&[1])));
    }

    #[test]
    fn skips_an_installer_that_is_gone_or_changed() {
        let current = Version::new(1, 0, 9);
        assert!(!ready(&pending("1.0.10", &[1, 2]), &current, None));
        assert!(!ready(&pending("1.0.10", &[1, 2]), &current, Some(&[9, 9])));
    }

    #[test]
    fn offers_a_waiting_installer_until_it_is_installed() {
        let folder = std::env::temp_dir().join(format!("janja-pending-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let installer = folder.join("Janja-rs-Setup-1.0.10.exe");
        std::fs::write(&installer, b"installer").unwrap();
        remember(&folder, "1.0.10", &installer, &Sha256::digest(b"installer"));

        let waiting_one = Some(("1.0.10".to_owned(), installer));
        assert_eq!(waiting(&folder, &Version::new(1, 0, 9)), waiting_one);
        // "Depois": still there on the next launch.
        assert_eq!(waiting(&folder, &Version::new(1, 0, 9)), waiting_one);
        // Installed: the marker goes.
        assert_eq!(waiting(&folder, &Version::new(1, 0, 10)), None);
        assert!(!folder.join(MARKER).exists());
        let _ = std::fs::remove_dir_all(folder);
    }
}
