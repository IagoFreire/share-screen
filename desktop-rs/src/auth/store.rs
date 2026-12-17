//! Keeps the login between launches. The session is a bearer credential for the relay, so
//! it never touches disk in clear: Windows DPAPI binds the file to this Windows user.

use std::path::{Path, PathBuf};

use super::Login;

pub struct SessionStore {
    path: PathBuf,
}

impl SessionStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// None when nothing is stored or the file can't be read back -- the user just logs in again.
    pub fn load(&self) -> Option<Login> {
        let sealed = std::fs::read(&self.path).ok()?;
        let plain = dpapi::unprotect(&sealed).ok()?;
        let login: Login = serde_json::from_slice(&plain).ok()?;
        (!login.session.is_empty() && !login.user.id.is_empty()).then_some(login)
    }

    pub fn save(&self, login: &Login) -> anyhow::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let sealed = dpapi::protect(&serde_json::to_vec(login)?)?;
        write_replacing(&self.path, &sealed)
    }

    pub fn clear(&self) -> anyhow::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }
}

/// Writes next to the file and renames over it, so a crash never leaves half a session.
fn write_replacing(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(windows)]
pub(crate) mod dpapi {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr() as *mut u8,
        }
    }

    /// Copies DPAPI's output and frees the buffer it allocated.
    fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: on success DPAPI hands back a LocalAlloc'd buffer of exactly cbData bytes,
        // owned by us; it is read once here and freed right after.
        let bytes =
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
        // SAFETY: the pointer came from DPAPI's LocalAlloc and is not used again.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        }
        bytes
    }

    pub fn protect(plain: &[u8]) -> anyhow::Result<Vec<u8>> {
        let input = blob(plain);
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` points into `plain`, alive for the call; `output` is filled by DPAPI.
        unsafe {
            CryptProtectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?
        };
        Ok(take(output))
    }

    pub fn unprotect(sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
        let input = blob(sealed);
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in protect().
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?
        };
        Ok(take(output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::User;

    fn sample() -> Login {
        Login {
            session: "signed-session".into(),
            user: User {
                id: "42".into(),
                username: "iago".into(),
                global_name: Some("Iago".into()),
                avatar_url: None,
            },
        }
    }

    #[test]
    fn keeps_a_login_sealed_and_reads_it_back() {
        let folder = std::env::temp_dir().join(format!("janja-store-test-{}", std::process::id()));
        let store = SessionStore::new(folder.join("session.bin"));

        store.save(&sample()).unwrap();
        let raw = std::fs::read(folder.join("session.bin")).unwrap();

        assert!(!String::from_utf8_lossy(&raw).contains("signed-session"));
        assert_eq!(store.load(), Some(sample()));
        store.clear().unwrap();
        assert_eq!(store.load(), None);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn treats_an_unreadable_file_as_logged_out() {
        let folder = std::env::temp_dir().join(format!("janja-store-bad-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("session.bin"), b"not sealed").unwrap();
        assert_eq!(SessionStore::new(folder.join("session.bin")).load(), None);
        let _ = std::fs::remove_dir_all(folder);
    }
}
