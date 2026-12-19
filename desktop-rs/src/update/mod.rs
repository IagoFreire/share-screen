//! The app updating itself from the GitHub Releases (electron-updater + updates.ts): a
//! check at startup and from the title bar's button, the newer installer downloaded by
//! itself and checked against GitHub's hash, then "Reiniciar e instalar" -- or, if the
//! app is closed first, offered again when it next opens (`pending`).

mod github;
mod pending;
mod tracker;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::runtime::Handle;

use tracker::Tracker;
pub use tracker::UpdateStatus;

/// The version this build is, as the panel shows it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const RELEASES_URL: &str =
    "https://api.github.com/repos/IagoFreire/share-screen/releases?per_page=30";
/// Inno Setup's quiet install; the installer opens the new version when it is done.
const INSTALLER_ARGS: [&str; 3] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];

type Repaint = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Updater {
    tracker: Arc<Mutex<Tracker>>,
    /// The downloaded installer, once it checked out.
    installer: Arc<Mutex<Option<PathBuf>>>,
    runtime: Handle,
    repaint: Repaint,
    /// Only an installed copy has something to update (`app.isPackaged`).
    supported: bool,
    /// The app's folder, where a downloaded update is remembered for the next launch.
    folder: PathBuf,
}

impl Updater {
    /// Checks once at startup when installed.
    /// An update downloaded last time is ready at once, with nothing to check.
    pub fn start(runtime: Handle, supported: bool, folder: PathBuf, repaint: Repaint) -> Self {
        let tracker = Arc::new(Mutex::new(Tracker::default()));
        let updater = Self {
            tracker,
            installer: Arc::default(),
            runtime,
            repaint,
            supported,
            folder,
        };
        match updater.waiting() {
            Some((version, installer)) => {
                if let Ok(mut slot) = updater.installer.lock() {
                    *slot = Some(installer);
                }
                updater.change(|tracker| tracker.downloaded(&version));
            }
            None => updater.check(),
        }
        updater
    }

    fn waiting(&self) -> Option<(String, PathBuf)> {
        if !self.supported {
            return None;
        }
        let current = semver::Version::parse(VERSION).ok()?;
        pending::waiting(&self.folder, &current)
    }

    /// The version downloaded and ready to install, for the popup at startup.
    pub fn ready_version(&self) -> Option<String> {
        match self.status() {
            UpdateStatus::Ready { version } => Some(version),
            _ => None,
        }
    }

    pub fn status(&self) -> UpdateStatus {
        if !self.supported {
            return UpdateStatus::Unsupported;
        }
        self.tracker
            .lock()
            .map(|tracker| tracker.status().clone())
            .unwrap_or(UpdateStatus::Idle)
    }

    fn change(&self, step: impl FnOnce(&mut Tracker)) {
        if let Ok(mut tracker) = self.tracker.lock() {
            step(&mut tracker);
        }
        (self.repaint)();
    }

    /// Looks for a newer release; one found downloads by itself.
    pub fn check(&self) {
        let busy = self.tracker.lock().map(|t| t.is_busy()).unwrap_or(true);
        if !self.supported || busy {
            return;
        }
        self.change(Tracker::checking);
        let updater = self.clone();
        self.runtime.spawn(async move {
            if let Err(error) = updater.find_and_download().await {
                eprintln!("The update check failed: {error:#}");
                updater.change(Tracker::failed);
            }
        });
    }

    async fn find_and_download(&self) -> anyhow::Result<()> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Janja/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let releases: serde_json::Value = http
            .get(RELEASES_URL)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let current = semver::Version::parse(VERSION)?;
        let Some(found) = github::newest(&releases, &current) else {
            self.change(Tracker::not_available);
            return Ok(());
        };
        let version = found.version.to_string();
        self.change(|tracker| tracker.available(&version));

        let path = std::env::temp_dir().join(&found.name);
        let mut response = http.get(&found.url).send().await?.error_for_status()?;
        let total = response.content_length().unwrap_or(found.size).max(1);
        let mut file = tokio::fs::File::create(&path).await?;
        let mut hasher = Sha256::new();
        let mut received = 0u64;
        while let Some(chunk) = response.chunk().await? {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            received += chunk.len() as u64;
            let percent = received as f64 * 100.0 / total as f64;
            self.change(|tracker| tracker.progress(percent));
        }
        file.flush().await?;
        drop(file);
        if hasher.finalize().as_slice() != found.sha256.as_slice() {
            let _ = tokio::fs::remove_file(&path).await;
            anyhow::bail!("the installer's hash does not match the release's");
        }
        pending::remember(&self.folder, &version, &path, &found.sha256);
        if let Ok(mut installer) = self.installer.lock() {
            *installer = Some(path);
        }
        self.change(|tracker| tracker.downloaded(&version));
        Ok(())
    }

    /// Starts the downloaded installer; the caller then quits so it can replace the app.
    pub fn launch_installer(&self) -> bool {
        let Some(path) = self.installer.lock().ok().and_then(|i| i.clone()) else {
            return false;
        };
        run_installer(&path)
    }
}

fn run_installer(path: &Path) -> bool {
    match std::process::Command::new(path).args(INSTALLER_ARGS).spawn() {
        Ok(_) => true,
        Err(error) => {
            eprintln!("Starting the installer failed: {error}");
            false
        }
    }
}
