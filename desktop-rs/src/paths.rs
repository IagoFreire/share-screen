//! Where the app keeps its files: its own folder, apart from the Electron app's, so both
//! can be installed side by side while this one catches up.

use std::path::PathBuf;

const DATA_FOLDER: &str = "Janja-rs";

#[derive(Debug, Clone)]
pub struct Paths {
    /// The folder itself, for the app's own markers.
    pub folder: PathBuf,
    /// The login, sealed with DPAPI.
    pub session: PathBuf,
    /// `{"autoAccept": bool}`.
    pub lol_settings: PathBuf,
    /// The last account's match history, for the phone while the League client is closed.
    pub lol_history: PathBuf,
    /// `{"hidden": bool}`: an admin's "assistir oculto".
    pub player_settings: PathBuf,
    /// `{"muted": [exe]}`: the apps this viewer muted for themself ("Sons").
    pub muted_apps: PathBuf,
    /// `{"lives": [[presenter, {volume, before_mute}]]}`: each live's sound as left.
    pub live_audio: PathBuf,
    /// The Transmitir dialog's choices (`broadcast::choice::Choice`).
    pub broadcast_settings: PathBuf,
    /// Microphone, sensitivity, devices and each person's volume (`voice::prefs`).
    pub voice_settings: PathBuf,
    /// Who already answered the poll on this PC (`vote_memory`).
    pub vote_memory: PathBuf,
    /// The last version whose "Novidades" were shown (`ui::whats_new`).
    pub whats_new: PathBuf,
}

impl Paths {
    /// Under %APPDATA% (the roaming profile, like Electron's userData).
    pub fn from_env() -> anyhow::Result<Self> {
        let app_data =
            std::env::var_os("APPDATA").ok_or_else(|| anyhow::anyhow!("APPDATA is not set"))?;
        let folder = PathBuf::from(app_data).join(DATA_FOLDER);
        std::fs::create_dir_all(&folder)?;
        Ok(Self {
            folder: folder.clone(),
            session: folder.join("session.bin"),
            lol_settings: folder.join("lol.json"),
            lol_history: folder.join("lol-history.json"),
            player_settings: folder.join("player.json"),
            muted_apps: folder.join("muted-apps.json"),
            live_audio: folder.join("live-audio.json"),
            broadcast_settings: folder.join("broadcast.json"),
            voice_settings: folder.join("voice.json"),
            vote_memory: folder.join("vote.json"),
            whats_new: folder.join("whats_new.json"),
        })
    }
}
