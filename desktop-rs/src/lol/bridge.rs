//! Runs for as long as the app does: watches the League client, accepts matches by itself
//! when asked to, and -- while logged in -- links the client to the same account's phone
//! through the relay's /lol socket. A port of `desktop/src/main/lol/bridge.ts`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use super::commands::{parse_command, run_command};
use super::history::{HistoryCache, parse_saved_history, read_match_history};
use super::lcu::{Lcu, find_credentials};
use super::state::{StateReader, read_rune_pages};
use super::types::{ClientMessage, Command, LolState, MatchHistory, ReadyResponse, RunePage};

const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Rune pages change rarely; re-reading them every tick would be wasted work.
const RUNES_EVERY_TICKS: u32 = 5;
const RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// The match history is read again this often while the client is open...
const HISTORY_EVERY: Duration = Duration::from_secs(2 * 60);
/// ...and as soon as the client reaches one of these phases, when a game may just have ended.
const AFTER_GAME_PHASES: [&str; 3] = ["EndOfGame", "Lobby", "None"];
/// When a read fails or the client doesn't know the account yet: wait this long, doubling.
const HISTORY_RETRY_FIRST: Duration = Duration::from_secs(5);

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// What the window shows about the bridge.
#[derive(Debug, Clone)]
pub struct BridgeStatus {
    pub lol: LolState,
    /// The phone link is up (logged in and connected to the relay).
    pub relay_connected: bool,
}

pub enum Control {
    /// After a login (Some) or logout (None): drop the relay connection and open a new one.
    Session(Option<String>),
}

pub struct BridgeConfig {
    /// The relay's /lol socket URL.
    pub relay_url: String,
    pub settings_path: PathBuf,
    /// Where the last account's match history is kept, for the phone while the client is closed.
    pub history_path: PathBuf,
}

pub struct BridgeHandle {
    pub status: Arc<Mutex<BridgeStatus>>,
    pub control: mpsc::UnboundedSender<Control>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// A history's content, leaving out when it was read: unchanged games aren't sent again.
fn history_key(history: &MatchHistory) -> String {
    serde_json::to_string(&MatchHistory {
        updated_at: 0,
        ..history.clone()
    })
    .unwrap_or_default()
}

struct HistoryReader {
    cache: Option<HistoryCache>,
    pending: Option<oneshot::Receiver<(HistoryCache, Option<MatchHistory>)>>,
    read_at: Option<Instant>,
    retry_at: Option<Instant>,
    retry_delay: Duration,
    last_phase: String,
}

impl HistoryReader {
    fn new() -> Self {
        Self {
            cache: Some(HistoryCache::default()),
            pending: None,
            read_at: None,
            retry_at: None,
            retry_delay: HISTORY_RETRY_FIRST,
            last_phase: String::new(),
        }
    }

    /// Read the history again as soon as the client is back (maybe with another account).
    fn reset(&mut self) {
        self.read_at = None;
        self.retry_at = None;
        self.retry_delay = HISTORY_RETRY_FIRST;
        self.last_phase.clear();
    }

    /// In the background: a first read goes through up to 20 games and must not hold up the state.
    fn maybe_start(&mut self, lcu: &Lcu, phase: &str) {
        let entered_after_game = phase != self.last_phase && AFTER_GAME_PHASES.contains(&phase);
        self.last_phase = phase.to_owned();
        let due = self.read_at.is_none_or(|at| at.elapsed() > HISTORY_EVERY) || entered_after_game;
        let waiting = self.retry_at.is_some_and(|at| Instant::now() < at);
        let Some(mut cache) = (if due && !waiting {
            self.cache.take()
        } else {
            None
        }) else {
            return;
        };
        let lcu = lcu.clone();
        let (done, pending) = oneshot::channel();
        self.pending = Some(pending);
        tokio::spawn(async move {
            let history = read_match_history(&lcu, &mut cache, now_ms()).await;
            let _ = done.send((cache, history));
        });
    }

    /// The finished read, if one just finished.
    fn take_result(&mut self) -> Option<Option<MatchHistory>> {
        let (cache, history) = self.pending.as_mut()?.try_recv().ok()?;
        self.pending = None;
        self.cache = Some(cache);
        match &history {
            Some(_) => {
                self.read_at = Some(Instant::now());
                self.retry_at = None;
                self.retry_delay = HISTORY_RETRY_FIRST;
            }
            // Logging in to the client takes a moment: until it knows the account, ask again later.
            None => {
                self.retry_at = Some(Instant::now() + self.retry_delay);
                self.retry_delay = (self.retry_delay * 2).min(HISTORY_EVERY);
            }
        }
        Some(history)
    }
}

struct Bridge {
    config: BridgeConfig,
    status: Arc<Mutex<BridgeStatus>>,
    auto_accept: bool,
    rune_pages: Vec<RunePage>,
    state: LolState,
    lcu: Option<Lcu>,
    reader: StateReader,
    ticks: u32,
    history: Option<MatchHistory>,
    history_reader: HistoryReader,
    session: Option<String>,
    socket: Option<Socket>,
    last_sent: String,
    last_history_sent: String,
}

impl Bridge {
    async fn send(&mut self, message: &ClientMessage<'_>) {
        let Some(socket) = self.socket.as_mut() else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(message) else {
            return;
        };
        if socket.send(Message::Binary(bytes.into())).await.is_err() {
            self.socket = None;
        }
    }

    async fn publish(&mut self) {
        let serialized = serde_json::to_string(&self.state).unwrap_or_default();
        if serialized == self.last_sent || self.socket.is_none() {
            return;
        }
        self.last_sent = serialized;
        let state = self.state.clone();
        self.send(&ClientMessage::State { state: &state }).await;
    }

    async fn publish_history(&mut self) {
        let Some(history) = self.history.clone() else {
            return;
        };
        let key = history_key(&history);
        if key == self.last_history_sent || self.socket.is_none() {
            return;
        }
        self.last_history_sent = key;
        self.send(&ClientMessage::History { history: &history })
            .await;
    }

    fn show(&self) {
        if let Ok(mut status) = self.status.lock() {
            status.lol = self.state.clone();
            status.relay_connected = self.socket.is_some();
        }
    }

    async fn read_once(&mut self) -> anyhow::Result<()> {
        let credentials = find_credentials().ok_or_else(|| anyhow::anyhow!("closed"))?;
        // A new lockfile means a restarted client: new port and password.
        if self
            .lcu
            .as_ref()
            .is_none_or(|lcu| *lcu.credentials() != credentials)
        {
            self.lcu = Some(Lcu::new(credentials)?);
        }
        let lcu = self.lcu.clone().expect("set just above");
        if self.ticks.is_multiple_of(RUNES_EVERY_TICKS) {
            self.rune_pages = read_rune_pages(&lcu).await;
        }
        self.ticks = self.ticks.wrapping_add(1);
        self.state = self
            .reader
            .read(&lcu, self.auto_accept, &self.rune_pages)
            .await?;
        self.history_reader.maybe_start(&lcu, &self.state.phase);
        if self.auto_accept
            && self
                .state
                .ready_check
                .as_ref()
                .is_some_and(|check| check.response == ReadyResponse::None)
        {
            run_command(&lcu, &Command::Accept).await?;
        }
        Ok(())
    }

    async fn refresh(&mut self) {
        if self.read_once().await.is_err() {
            self.lcu = None;
            self.ticks = 0;
            self.rune_pages.clear();
            self.history_reader.reset();
            self.state = LolState::closed(self.auto_accept);
        }
        if let Some(Some(history)) = self.history_reader.take_result() {
            let changed = self
                .history
                .as_ref()
                .is_none_or(|old| history_key(old) != history_key(&history));
            self.history = Some(history);
            if changed {
                self.save_history();
            }
        }
        self.publish().await;
        self.publish_history().await;
        self.show();
    }

    fn save_history(&self) {
        let Some(history) = &self.history else { return };
        if let Ok(json) = serde_json::to_string(history)
            && let Err(error) = std::fs::write(&self.config.history_path, json)
        {
            eprintln!("Saving the LoL match history failed: {error}");
        }
    }

    async fn handle_command(&mut self, raw: &Value) {
        let Some(command) = parse_command(raw) else {
            return;
        };
        let result = match &command {
            Command::SetAutoAccept(enabled) => {
                self.auto_accept = *enabled;
                let json = serde_json::json!({ "autoAccept": enabled }).to_string();
                std::fs::write(&self.config.settings_path, json).map_err(anyhow::Error::from)
            }
            other => match &self.lcu {
                Some(lcu) => run_command(lcu, other).await,
                None => Err(anyhow::anyhow!("O cliente do LoL está fechado.")),
            },
        };
        match result {
            Ok(()) => {
                self.ticks = 0; // re-read rune pages on the next refresh
                self.refresh().await;
            }
            Err(error) => {
                self.send(&ClientMessage::Error {
                    message: format!("O cliente do LoL recusou: {error}"),
                })
                .await;
            }
        }
    }

    async fn connect(&mut self) {
        self.socket = None;
        let Some(session) = self.session.clone() else {
            return;
        };
        match tokio_tungstenite::connect_async(self.config.relay_url.as_str()).await {
            Ok((socket, _)) => {
                self.socket = Some(socket);
                self.last_sent.clear();
                self.last_history_sent.clear();
                self.send(&ClientMessage::Hello {
                    role: "host",
                    session: &session,
                })
                .await;
                self.publish().await;
                self.publish_history().await;
            }
            Err(error) => eprintln!("The relay's /lol socket refused: {error}"),
        }
        self.show();
    }

    /// The next message from the relay, or pending forever without a socket.
    async fn next_message(
        socket: &mut Option<Socket>,
    ) -> Option<Result<Message, tokio_tungstenite::tungstenite::Error>> {
        match socket.as_mut() {
            Some(socket) => socket.next().await,
            None => std::future::pending().await,
        }
    }

    async fn run(mut self, mut control: mpsc::UnboundedReceiver<Control>) {
        let mut poll = tokio::time::interval(POLL_INTERVAL);
        let reconnect = tokio::time::sleep(Duration::MAX);
        tokio::pin!(reconnect);
        self.connect().await;
        loop {
            tokio::select! {
                _ = poll.tick() => self.refresh().await,
                message = Self::next_message(&mut self.socket) => match message {
                    Some(Ok(Message::Binary(bytes))) => {
                        if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                            && value["kind"] == "command"
                        {
                            self.handle_command(&value["command"]).await;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => {
                        self.socket = None;
                        self.show();
                        reconnect.as_mut().reset(tokio::time::Instant::now() + RECONNECT_DELAY);
                    }
                },
                () = &mut reconnect, if self.socket.is_none() && self.session.is_some() => {
                    reconnect.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(3600 * 24 * 365));
                    self.connect().await;
                    if self.socket.is_none() {
                        reconnect.as_mut().reset(tokio::time::Instant::now() + RECONNECT_DELAY);
                    }
                }
                command = control.recv() => match command {
                    Some(Control::Session(session)) => {
                        if let Some(mut socket) = self.socket.take() {
                            let _ = socket.close(None).await;
                        }
                        self.session = session;
                        self.connect().await;
                    }
                    None => return,
                },
            }
        }
    }
}

fn load_auto_accept(path: &PathBuf) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|saved| saved["autoAccept"] == true)
}

/// Starts the bridge on the current tokio runtime.
pub fn spawn(config: BridgeConfig, session: Option<String>) -> BridgeHandle {
    let auto_accept = load_auto_accept(&config.settings_path);
    let history = std::fs::read_to_string(&config.history_path)
        .ok()
        .and_then(|text| parse_saved_history(&text));
    let status = Arc::new(Mutex::new(BridgeStatus {
        lol: LolState::closed(auto_accept),
        relay_connected: false,
    }));
    let (control, receiver) = mpsc::unbounded_channel();
    let bridge = Bridge {
        config,
        status: Arc::clone(&status),
        auto_accept,
        rune_pages: Vec::new(),
        state: LolState::closed(auto_accept),
        lcu: None,
        reader: StateReader::default(),
        ticks: 0,
        history,
        history_reader: HistoryReader::new(),
        session,
        socket: None,
        last_sent: String::new(),
        last_history_sent: String::new(),
    };
    tokio::spawn(bridge.run(receiver));
    BridgeHandle { status, control }
}
