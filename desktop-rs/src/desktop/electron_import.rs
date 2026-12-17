//! Brings over what the Electron Janja kept, the first time this app starts after
//! replacing it: the login (so nobody logs in again), whether the poll was answered, and
//! the League settings and match history. Runs once; a marker file remembers that.
//!
//! The Electron login is `safeStorage`'s: "v10", a 12-byte nonce, then AES-256-GCM
//! ciphertext and tag, under a key that "Local State" keeps sealed with DPAPI.

use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, Result, bail};
use base64::Engine;

use crate::auth::Login;
use crate::auth::store::{SessionStore, dpapi};
use crate::paths::Paths;
use crate::vote_memory::VoteMemory;

/// The Electron app's data folder name (appIdentity.ts's USER_DATA_FOLDER).
const ELECTRON_FOLDER: &str = "ScreenShare";
const MARKER: &str = "electron-import.done";
const SEALED_PREFIX: &[u8] = b"v10";
const NONCE_BYTES: usize = 12;
const KEY_PREFIX: &[u8] = b"DPAPI";
/// voteMemory.ts's key, followed by the user's id.
const VOTE_KEY: &str = "screenshare-bot:vote-passed:";

/// What came over.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub login: bool,
}

/// Imports once; a later start (or a later logout) never brings the old login back.
pub fn run(paths: &Paths, store: &SessionStore, votes: &VoteMemory) -> Imported {
    let Some(source) = electron_folder() else {
        return Imported::default();
    };
    let marker = paths.folder.join(MARKER);
    if marker.exists() || !source.exists() {
        return Imported::default();
    }
    let imported = import(&source, paths, store, votes);
    if let Err(error) = std::fs::write(&marker, b"") {
        eprintln!("janja: não deu para marcar a importação do app antigo: {error}");
    }
    imported
}

fn electron_folder() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|folder| PathBuf::from(folder).join(ELECTRON_FOLDER))
}

fn import(source: &Path, paths: &Paths, store: &SessionStore, votes: &VoteMemory) -> Imported {
    copy_if_missing(&source.join("lol.json"), &paths.lol_settings);
    copy_if_missing(&source.join("lol-history.json"), &paths.lol_history);
    if store.load().is_some() {
        return Imported::default();
    }
    let login = match read_login(source) {
        Ok(login) => login,
        Err(error) => {
            eprintln!("janja: login do app antigo não veio: {error:#}");
            return Imported::default();
        }
    };
    if let Err(error) = store.save(&login) {
        eprintln!("janja: não deu para guardar o login do app antigo: {error:#}");
        return Imported::default();
    }
    if passed_poll(source, &login.user.id) {
        votes.remember(&login.user.id);
    }
    Imported { login: true }
}

fn copy_if_missing(from: &Path, to: &Path) {
    if from.exists()
        && !to.exists()
        && let Err(error) = std::fs::copy(from, to)
    {
        eprintln!("janja: não deu para copiar {}: {error}", from.display());
    }
}

fn read_login(source: &Path) -> Result<Login> {
    let state = std::fs::read_to_string(source.join("Local State")).context("Local State")?;
    let key = master_key(&state)?;
    let sealed = std::fs::read(source.join("session.bin")).context("session.bin")?;
    let plain = open_sealed(&key, &sealed)?;
    let login: Login = serde_json::from_slice(&plain).context("login")?;
    if login.session.is_empty() || login.user.id.is_empty() {
        bail!("login vazio");
    }
    Ok(login)
}

/// "Local State"'s `os_crypt.encrypted_key`: base64 of "DPAPI" and the sealed key.
fn master_key(local_state: &str) -> Result<Vec<u8>> {
    let state: serde_json::Value = serde_json::from_str(local_state)?;
    let encoded = state["os_crypt"]["encrypted_key"]
        .as_str()
        .context("sem os_crypt.encrypted_key")?;
    let sealed = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    let Some(sealed) = sealed.strip_prefix(KEY_PREFIX) else {
        bail!("chave sem DPAPI");
    };
    dpapi::unprotect(sealed)
}

/// "v10" + nonce + AES-256-GCM ciphertext and tag.
pub fn open_sealed(key: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
    let Some(rest) = sealed.strip_prefix(SEALED_PREFIX) else {
        bail!("formato desconhecido");
    };
    if rest.len() <= NONCE_BYTES {
        bail!("curto demais");
    }
    let (nonce, ciphertext) = rest.split_at(NONCE_BYTES);
    let cipher = Aes256Gcm::new_from_slice(key).context("chave")?;
    cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| anyhow::anyhow!("não abriu"))
}

/// Whether Electron's localStorage marks this user as past the poll. Its LevelDB files
/// keep keys as plain text; a logout removes the login along with the mark, so a key
/// still there next to a stored login means the poll was answered.
fn passed_poll(source: &Path, user_id: &str) -> bool {
    let needle = format!("{VOTE_KEY}{user_id}");
    let folder = source.join("Local Storage").join("leveldb");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        std::fs::read(entry.path()).is_ok_and(|bytes| contains(&bytes, needle.as_bytes()))
    })
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes_gcm::aead::OsRng;
    use aes_gcm::aead::rand_core::RngCore;

    fn seal(key: &[u8], plain: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; NONCE_BYTES];
        OsRng.fill_bytes(&mut nonce);
        let cipher = Aes256Gcm::new_from_slice(key).unwrap();
        let ciphertext = cipher.encrypt(Nonce::from_slice(&nonce), plain).unwrap();
        [SEALED_PREFIX, &nonce, &ciphertext].concat()
    }

    #[test]
    fn opens_what_electron_sealed() {
        let key = [7u8; 32];
        let sealed = seal(&key, br#"{"session":"s"}"#);
        assert_eq!(open_sealed(&key, &sealed).unwrap(), br#"{"session":"s"}"#);
    }

    #[test]
    fn refuses_a_wrong_key_or_format() {
        let sealed = seal(&[7u8; 32], b"x");
        assert!(open_sealed(&[8u8; 32], &sealed).is_err());
        assert!(open_sealed(&[7u8; 32], b"v11abc").is_err());
    }

    #[test]
    fn finds_the_poll_mark_in_raw_bytes() {
        assert!(contains(
            b"\x01\x02screenshare-bot:vote-passed:42\x00",
            b"vote-passed:42"
        ));
        assert!(!contains(b"vote-passed:4", b"vote-passed:42"));
    }

    #[test]
    #[ignore = "reads this PC's Electron Janja login"]
    fn reads_this_pcs_electron_login() {
        let login = read_login(&electron_folder().unwrap()).expect("login");
        assert!(!login.user.id.is_empty());
        assert!(passed_poll(&electron_folder().unwrap(), &login.user.id));
    }
}
