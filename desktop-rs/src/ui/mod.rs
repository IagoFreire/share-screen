//! The window (main.ts + desktopApp.ts): the title bar, then the login screen or the
//! logged-in layout. Network work runs on the tokio runtime and comes back as `Event`s.

mod account_menu;
mod chrome;
mod compress_page;
mod compress_text;
mod dialog;
mod going_live;
mod lives;
mod login;
mod pair_dialog;
mod pip;
mod remote_windows;
mod player_menus;
mod shell;
mod stage;
mod theme;
mod transmit;
mod transmit_settings;
mod update_control;
mod video_paint;
mod voice_panel;
mod voice_rooms;
mod vote_poll;
mod whats_new;
mod widgets;

use std::sync::{Arc, mpsc};

use eframe::egui::{self, Rect, pos2};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::auth::Login;
use crate::auth::loopback::login_with_discord;
use crate::auth::store::SessionStore;
use crate::compress::Compressor;
use crate::desktop::deep_link::{self, TransmitLink};
use crate::desktop::instance::Launches;
use crate::desktop::tray::{self, AppTray, TrayCommand};
use crate::desktop::{install, toast};
use crate::lol::bridge::{self, BridgeConfig, BridgeHandle, Control};
use crate::paths::Paths;
use crate::place::{self, LivePlace, PlaceInput, PlaceKind, VoiceRoomSeat};
use crate::player::live_audio::LiveVolumes;
use crate::player::muted::MutedApps;
use crate::player::remote::ControlChoice;
use crate::player::{HiddenWatch, MediaRouter, Player};
use crate::relay::ActiveBroadcast;
use crate::relay::room::{self, Endpoints, RoomConnection, RoomEvent, RoomTarget};
use crate::relay::voice::{self, VoiceEvent, VoicePoller, VoiceState};
use crate::server::{Server, origin_candidates};
use crate::sidebar;
use crate::update::Updater;
use crate::voice::session::{self as voice_rooms_session, Outcome, VoiceSession};
use crate::vote_memory::VoteMemory;
use going_live::{Broadcasting, Connection, LiveEvent, Notice};
use lives::{Lives, Names, Opening, Tile, TileAction};
use login::{LoginAction, LoginForm};
use pair_dialog::PairDialog;
use pip::PipAction;
use shell::{ShellAction, ShellModel};
use stage::StageAction;
use update_control::UpdateAction;
use voice_rooms::VoiceAction;
use vote_poll::VotePoll;
use whats_new::WhatsNew;

enum Event {
    ServerReady(Server),
    LoginFinished(Result<Login, String>),
    Voice(VoiceEvent),
    /// From the room connection numbered `generation`; older ones are ignored.
    Room {
        generation: u64,
        event: RoomEvent,
    },
    /// From the connection of extra live `id`, in the grid.
    Extra {
        id: u64,
        event: RoomEvent,
    },
    /// About going live attempt number `attempt`.
    Live {
        attempt: u64,
        event: LiveEvent,
    },
}

/// Sends events to the window from any thread, and wakes it.
#[derive(Clone)]
struct Events {
    sender: mpsc::Sender<Event>,
    ctx: egui::Context,
}

impl Events {
    fn send(&self, event: Event) {
        let _ = self.sender.send(event);
        self.ctx.request_repaint();
    }
}

/// Everything that only exists while logged in.
struct Session {
    login: Login,
    voice: VoiceState,
    poller: Option<VoicePoller>,
    place: Option<LivePlace>,
    room: Option<RoomConnection>,
    player: Option<Player>,
    /// The room the player is in: the place's, or another an admin opened a live in.
    player_room: Option<String>,
    /// Lives open next to the player's, and those in picture-in-picture.
    lives: Lives,
    generation: u64,
    /// `None` until the relay says; the lobby is tried only while it could be `true`.
    is_admin: Option<bool>,
    broadcasts: Vec<ActiveBroadcast>,
    selected_guild: Option<Option<String>>,
    was_focused: bool,
    /// Your own live; dropping it (logging out) ends it.
    broadcasting: Broadcasting,
    /// The app's voice rooms; dropping it (logging out) leaves them.
    rooms: Option<VoiceSession>,
}

/// A room the server named but hasn't listed yet (`UNLISTED_ROOM_NAME`).
const UNLISTED_ROOM_NAME: &str = "Sala de voz";

impl Session {
    /// What decides where the app is (`PlaceInput`).
    fn place_input(&self) -> PlaceInput<'_> {
        let rooms = self.rooms.as_ref().map(VoiceSession::state);
        let voice_room = rooms.and_then(|state| {
            let id = state.room_id.as_deref()?;
            let name = state
                .room()
                .map_or(UNLISTED_ROOM_NAME, |room| room.name.as_str());
            Some(VoiceRoomSeat { id, name })
        });
        PlaceInput {
            discord: &self.voice,
            voice_room,
            voice_room_unsettled: rooms.is_none_or(|state| !state.connected || state.rejoining),
        }
    }
}

impl Session {
    fn new(login: Login) -> Self {
        Self {
            login,
            voice: VoiceState::Unknown,
            poller: None,
            place: None,
            room: None,
            player: None,
            player_room: None,
            lives: Lives::default(),
            generation: 0,
            is_admin: None,
            broadcasts: Vec::new(),
            selected_guild: None,
            was_focused: true,
            broadcasting: Broadcasting::default(),
            rooms: None,
        }
    }
}

pub struct JanjaApp {
    runtime: Handle,
    paths: Paths,
    store: SessionStore,
    receiver: mpsc::Receiver<Event>,
    events: Events,
    server: Option<Server>,
    bridge: Option<BridgeHandle>,
    session: Option<Session>,
    form: LoginForm,
    /// The player fills the whole window.
    fullscreen: bool,
    /// Whether the window was maximized before "Tela cheia", to maximize it again after.
    maximized_before_fullscreen: bool,
    /// An admin's "assistir oculto", remembered between runs.
    hidden: HiddenWatch,
    /// The apps muted for this viewer only ("Sons"), remembered between runs.
    muted_apps: MutedApps,
    /// Each live's player sound as it was left (`live-audio.json`).
    live_volumes: LiveVolumes,
    /// Waiting for the browser; sending on it (or dropping it) gives up.
    discord_cancel: Option<oneshot::Sender<()>>,
    /// Later launches of the app (`second-instance`).
    launches: Launches,
    tray: Option<AppTray>,
    tray_commands: Option<mpsc::Receiver<TrayCommand>>,
    updater: Updater,
    /// "Sair" or an update: the window closes for real, live or not.
    quitting: bool,
    /// Tucked into the tray mid-broadcast.
    tucked: bool,
    /// A janja:// link, kept until there is a login to open the dialog with.
    pending_transmit: Option<TransmitLink>,
    /// "Conectar celular".
    pair: Option<PairDialog>,
    /// "Em quem você votou?", before anything else.
    poll: Option<VotePoll>,
    /// The stored login, held back until the poll is answered.
    pending_login: Option<Login>,
    votes: VoteMemory,
    /// "Novidades", once the app is open after an update.
    whats_new: Option<WhatsNew>,
    /// An update downloaded before this launch: the popup asking to install it now.
    update_offer: Option<String>,
    /// "Histórico de atualizações", opened from the update panel.
    history_open: bool,
    /// "Compactar vídeo": its work goes on while other pages are open.
    compress: Compressor,
    compress_open: bool,
}

impl JanjaApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        runtime: Handle,
        paths: Paths,
        launches: Launches,
        args: &[String],
    ) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        if let Some(render_state) = &cc.wgpu_render_state {
            video_paint::install(render_state);
        }
        launches.attach(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        let store = SessionStore::new(paths.session.clone());
        let hidden_watch = HiddenWatch::load(paths.player_settings.clone());
        let muted_apps = MutedApps::load(paths.muted_apps.clone());
        let live_volumes = LiveVolumes::load(paths.live_audio.clone());
        let (sender, receiver) = mpsc::channel();
        let events = Events {
            sender,
            ctx: cc.egui_ctx.clone(),
        };

        let ready = events.clone();
        runtime.spawn(async move {
            ready.send(Event::ServerReady(Server::pick(origin_candidates()).await));
        });

        // The poll runs until a user gets through once; logging out asks again.
        let votes = VoteMemory::new(paths.vote_memory.clone());
        // Replacing the Electron app: its login, poll answer and League settings.
        let imported = crate::desktop::electron_import::run(&paths, &store, &votes);
        let whats_new = WhatsNew::at_start(paths.whats_new.clone(), imported.login);
        let stored = store.load();
        let needs_poll = stored
            .as_ref()
            .is_none_or(|login| !votes.has_passed(&login.user.id));
        let (session, pending_login) = if needs_poll {
            (None, stored)
        } else {
            (stored.map(Session::new), None)
        };
        let (tray, tray_commands) = match AppTray::create(&cc.egui_ctx, chrome::JANJA_PNG) {
            Some((tray, commands)) => (Some(tray), Some(commands)),
            None => (None, None),
        };
        let repaint = cc.egui_ctx.clone();
        let compress = Compressor::new(Arc::new(move || repaint.request_repaint()));
        let repaint = cc.egui_ctx.clone();
        let updater = Updater::start(
            runtime.clone(),
            install::is_installed(),
            paths.folder.clone(),
            Arc::new(move || repaint.request_repaint()),
        );
        let update_offer = updater.ready_version();

        Self {
            session,
            runtime,
            paths,
            store,
            receiver,
            events,
            server: None,
            bridge: None,
            form: LoginForm::default(),
            fullscreen: false,
            maximized_before_fullscreen: false,
            hidden: hidden_watch,
            muted_apps,
            live_volumes,
            discord_cancel: None,
            launches,
            tray,
            tray_commands,
            updater,
            quitting: false,
            tucked: false,
            pending_transmit: deep_link::find_transmit_link(args),
            pair: None,
            poll: needs_poll.then(VotePoll::default),
            pending_login,
            votes,
            whats_new,
            update_offer,
            history_open: false,
            compress,
            compress_open: false,
        }
    }

    fn handle_events(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::ServerReady(server) => self.server_ready(server),
                Event::LoginFinished(result) => self.login_finished(result),
                Event::Voice(VoiceEvent::Changed(state)) => {
                    if let Some(session) = &mut self.session {
                        session.voice = state;
                    }
                    self.follow_place();
                }
                Event::Voice(VoiceEvent::SessionInvalid) => self.log_out(),
                Event::Room { generation, event } => self.room_event(generation, event),
                Event::Extra { id, event } => {
                    if event == RoomEvent::SessionInvalid {
                        self.log_out();
                    } else if let Some(session) = &mut self.session {
                        session.lives.on_event(id, &event);
                    }
                }
                Event::Live { attempt, event } => {
                    let notice = self
                        .session
                        .as_mut()
                        .and_then(|session| session.broadcasting.on_event(attempt, event));
                    if let Some(notice) = notice {
                        self.notify(notice);
                    }
                }
            }
        }
        self.poll_voice_rooms();
    }

    /// Takes in what the voice socket said; a seat taken or left moves the player too.
    fn poll_voice_rooms(&mut self) {
        let Some(rooms) = self.session.as_mut().and_then(|s| s.rooms.as_mut()) else {
            return;
        };
        for outcome in rooms.poll() {
            match outcome {
                Outcome::SessionInvalid => {
                    self.log_out();
                    return;
                }
                Outcome::OpenTransmit { room_id, guild_id } => {
                    self.open_transmit_from_activity(room_id, guild_id);
                }
            }
        }
        self.follow_place();
    }

    /// "Compartilhar tela" in the Discord Activity: the window comes up with the Transmitir
    /// dialog for that room; nothing already going is ended for you.
    fn open_transmit_from_activity(&mut self, room_id: String, guild_id: Option<String>) {
        self.events
            .ctx
            .send_viewport_cmd(egui::ViewportCommand::Focus);
        let Some(session) = &mut self.session else {
            return;
        };
        if session.broadcasting.is_live() {
            return;
        }
        let here = place::transmit_place(&session.place_input());
        let name = here
            .filter(|place| place.room_id == room_id)
            .map_or_else(|| "canal de voz".to_owned(), |place| place.name);
        let kind = if crate::relay::voice_room_id_of_live(&room_id).is_some() {
            PlaceKind::VoiceRoom
        } else {
            PlaceKind::Discord
        };
        let place = LivePlace {
            kind,
            room_id,
            guild_id,
            name,
        };
        let settings = self.paths.broadcast_settings.clone();
        session.broadcasting.transmit_clicked(Some(place), settings);
    }

    fn server_ready(&mut self, server: Server) {
        let config = BridgeConfig {
            relay_url: server.lol_socket_url(),
            settings_path: self.paths.lol_settings.clone(),
            history_path: self.paths.lol_history.clone(),
        };
        let token = self
            .session
            .as_ref()
            .map(|session| &session.login)
            .or(self.pending_login.as_ref())
            .map(|login| login.session.clone());
        let _guard = self.runtime.enter();
        self.bridge = Some(bridge::spawn(config, token));
        self.server = Some(server);
        self.start_session();
    }

    fn login_finished(&mut self, result: Result<Login, String>) {
        let was_code = self.form.code_busy;
        self.discord_cancel = None;
        self.form.discord_waiting = false;
        self.form.code_busy = false;
        match result {
            Ok(login) => {
                if let Err(error) = self.store.save(&login) {
                    eprintln!("Saving the login failed: {error}");
                }
                self.tell_bridge(Some(login.session.clone()));
                // Answered the poll just before logging in.
                self.votes.remember(&login.user.id);
                self.form = LoginForm::default();
                self.session = Some(Session::new(login));
                self.start_session();
            }
            Err(message) if was_code => self.form.code_error = message,
            Err(message) => self.form.discord_error = message,
        }
    }

    /// Starts following the user's voice channel, once both a login and a relay exist.
    fn start_session(&mut self) {
        let (Some(server), Some(session)) = (&self.server, &mut self.session) else {
            return;
        };
        if session.poller.is_some() {
            return;
        }
        let ctx = self.events.ctx.clone();
        session.rooms = Some(VoiceSession::start(
            &self.runtime,
            voice_rooms_session::Endpoints {
                url: server.voice_socket_url(),
                session: session.login.session.clone(),
                name: session.login.user.display_name().to_owned(),
                avatar_url: session.login.user.avatar_url.clone(),
            },
            self.paths.voice_settings.clone(),
            Arc::new(move || ctx.request_repaint()),
        ));
        let events = self.events.clone();
        session.poller = Some(voice::start(
            &self.runtime,
            server.clone(),
            session.login.session.clone(),
            Arc::new(move |event| events.send(Event::Voice(event))),
        ));
    }

    /// Moves the room connection to where the user is now (`followPlace`).
    fn follow_place(&mut self) {
        let (Some(server), Some(session)) = (&self.server, &mut self.session) else {
            return;
        };
        let next = place::player_place(
            &session.place_input(),
            session.place.as_ref(),
            session.is_admin != Some(false),
        );
        let same_room =
            next.as_ref().map(|p| &p.room_id) == session.place.as_ref().map(|p| &p.room_id);
        if same_room {
            session.place = next; // maybe renamed
            return;
        }
        session.player = None;
        session.room = None;
        session.player_room = None;
        session.broadcasts.clear();
        session.generation += 1;
        if let Some(place) = &next {
            if place.kind == PlaceKind::Discord {
                session.selected_guild = Some(place.guild_id.clone());
            }
            let generation = session.generation;
            let events = self.events.clone();
            let router = Arc::new(MediaRouter::default());
            let media = Arc::clone(&router);
            let connection = room::connect(
                &self.runtime,
                Endpoints {
                    url: server.relay_socket_url(),
                    user_id: session.login.user.id.clone(),
                    token: session.login.session.clone(),
                    hidden: self.hidden.flag(),
                    polls_broadcasts: true,
                },
                RoomTarget {
                    room_id: place.room_id.clone(),
                    guild_id: place.guild_id.clone(),
                },
                Arc::new(move |event| events.send(Event::Room { generation, event })),
                Arc::new(move |frame| media.route(frame)),
            );
            session.player = Some(Player::new(
                &self.events.ctx,
                &session.login.user.id,
                connection.control(),
                router,
                self.hidden.clone(),
                (self.muted_apps.clone(), self.live_volumes.clone()),
            ));
            session.room = Some(connection);
            session.player_room = Some(place.room_id.clone());
        }
        session.place = next;
    }

    fn room_event(&mut self, generation: u64, event: RoomEvent) {
        let Some(session) = &mut self.session else {
            return;
        };
        if generation != session.generation {
            return;
        }
        if let Some(player) = &mut session.player {
            player.on_event(&event);
        }
        match event {
            RoomEvent::Joined { is_admin, .. } => session.is_admin = Some(is_admin),
            RoomEvent::Broadcasts(broadcasts) => session.broadcasts = broadcasts,
            RoomEvent::Refused(message) => {
                let in_lobby = session
                    .place
                    .as_ref()
                    .is_some_and(|p| p.kind == PlaceKind::Lobby);
                if in_lobby {
                    session.is_admin = Some(false);
                    self.follow_place();
                } else {
                    eprintln!("The relay refused the room: {message}");
                }
            }
            RoomEvent::SessionInvalid => self.log_out(),
            RoomEvent::RoomFull => eprintln!("The relay's room is full"),
            RoomEvent::StreamsChanged(_)
            | RoomEvent::ViewerCount(_)
            | RoomEvent::ViewingPaused
            | RoomEvent::ViewingResumed
            | RoomEvent::Viewers(_)
            | RoomEvent::AudioStatus { .. }
            | RoomEvent::LayerChanged(_)
            | RoomEvent::RemoteControl { .. }
            | RoomEvent::Disconnected => {}
        }
    }

    fn log_out(&mut self) {
        if let Err(error) = self.store.clear() {
            eprintln!("Clearing the login failed: {error}");
        }
        self.tell_bridge(None);
        // The next login answers the poll again.
        if let Some(session) = &self.session {
            self.votes.forget(&session.login.user.id);
        }
        self.session = None;
        self.pending_login = None;
        self.pair = None;
        self.poll = Some(VotePoll::default());
    }

    fn tell_bridge(&self, session: Option<String>) {
        if let Some(bridge) = &self.bridge {
            let _ = bridge.control.send(Control::Session(session));
        }
    }

    fn run_login<F>(&self, work: F)
    where
        F: std::future::Future<Output = Result<Login, String>> + Send + 'static,
    {
        let events = self.events.clone();
        self.runtime.spawn(async move {
            events.send(Event::LoginFinished(work.await));
        });
    }

    fn login_action(&mut self, action: LoginAction) {
        let Some(server) = self.server.clone() else {
            return;
        };
        match action {
            LoginAction::Discord => {
                let (cancel, cancelled) = oneshot::channel();
                self.discord_cancel = Some(cancel);
                self.form.discord_waiting = true;
                self.form.discord_error.clear();
                self.run_login(async move { login_with_discord(&server, cancelled).await });
            }
            LoginAction::Cancel => {
                if let Some(cancel) = self.discord_cancel.take() {
                    let _ = cancel.send(());
                }
            }
            LoginAction::Code(code) => {
                self.form.code_busy = true;
                self.form.code_error.clear();
                self.run_login(async move { server.login_with_code(&code).await });
            }
        }
    }

    fn shell_action(&mut self, action: ShellAction) {
        match action {
            ShellAction::OpenCompress => self.compress_open = true,
            ShellAction::SelectServer(guild_id) => {
                self.compress_open = false;
                if let Some(session) = &mut self.session {
                    session.selected_guild = Some(guild_id);
                }
            }
            ShellAction::Logout => self.log_out(),
            ShellAction::Pick { room_id, slot } => {
                self.compress_open = false;
                self.pick(&room_id, slot);
            }
            ShellAction::AddLive { room_id, slot } => {
                self.compress_open = false;
                self.add_live(&room_id, slot);
            }
            ShellAction::Leave => {
                if let Some(player) = self.session.as_mut().and_then(|s| s.player.as_mut()) {
                    player.leave();
                }
            }
            ShellAction::Transmit => {
                if let Some(session) = &mut self.session {
                    let place = place::transmit_place(&session.place_input());
                    let settings = self.paths.broadcast_settings.clone();
                    session.broadcasting.transmit_clicked(place, settings);
                }
            }
            ShellAction::ConnectPhone => {
                if let (Some(server), Some(session)) = (&self.server, &self.session) {
                    self.pair = Some(PairDialog::open(
                        self.runtime.clone(),
                        server.clone(),
                        session.login.clone(),
                        &self.events.ctx,
                    ));
                }
            }
            ShellAction::Voice(VoiceAction::PickLive { room_id, slot }) => {
                self.compress_open = false;
                self.pick(&room_id, slot);
            }
            ShellAction::Voice(action) => {
                if let Some(rooms) = self.session.as_mut().and_then(|s| s.rooms.as_mut()) {
                    apply_voice_action(rooms, action);
                }
            }
        }
    }

    /// A live picked in the sidebar (`pickBroadcast` → `openBroadcast`).
    fn pick(&mut self, room_id: &str, slot: u8) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(broadcast) = session
            .broadcasts
            .iter()
            .find(|b| b.room_id == room_id && b.slot == slot)
            .cloned()
        else {
            return;
        };
        // Already open next to the player's live.
        if session.lives.contains(room_id, slot) {
            return;
        }
        let Some(player) = &mut session.player else {
            return;
        };
        if session.player_room.as_deref() == Some(room_id) {
            player.pick(slot);
        } else {
            let own = broadcast.presenter_id.as_deref() == Some(session.login.user.id.as_str());
            player.hop(&broadcast, own);
            session.player_room = Some(broadcast.room_id.clone());
        }
    }

    /// "+": the live opens next to the one on screen, on its own connection. With nothing
    /// on screen it simply plays, as a click would.
    fn add_live(&mut self, room_id: &str, slot: u8) {
        let (Some(server), Some(session)) = (&self.server, &mut self.session) else {
            return;
        };
        let main_watching = session.player.as_ref().and_then(|player| {
            let current = player.watch.current()?.slot;
            Some((session.player_room.as_deref()?, current))
        });
        if main_watching.is_none() {
            self.pick(room_id, slot);
            return;
        }
        let on_screen = 1 + session.lives.extras.len();
        if main_watching == Some((room_id, slot))
            || session.lives.contains(room_id, slot)
            || on_screen >= lives::MAX_LIVES
        {
            return;
        }
        let Some(broadcast) = session
            .broadcasts
            .iter()
            .find(|b| b.room_id == room_id && b.slot == slot)
            .cloned()
        else {
            return;
        };
        let opening = Opening {
            runtime: &self.runtime,
            events: &self.events,
            url: server.relay_socket_url(),
            user_id: &session.login.user.id,
            token: &session.login.session,
            hidden: &self.hidden,
            muted: &self.muted_apps,
            volumes: &self.live_volumes,
        };
        session.lives.open(opening, &broadcast);
    }

    fn tile_action(&mut self, ctx: &egui::Context, action: TileAction) {
        let Some(session) = &mut self.session else {
            return;
        };
        match action {
            TileAction::BringBack(key) => session.lives.bring_back(key),
            TileAction::Stage(_, StageAction::ToggleFullscreen) => {
                self.set_fullscreen(ctx, !self.fullscreen);
            }
            TileAction::Stage(tile, StageAction::PopOut) => {
                session.lives.pop_out(ctx, tile, session.player.as_ref());
            }
            TileAction::Stage(tile, StageAction::Close) => close_tile(session, tile),
        }
    }

    /// The picture-in-picture windows, and what was pressed in them.
    fn show_pips(&mut self, ctx: &egui::Context) {
        let Some(session) = &mut self.session else {
            return;
        };
        let names = Names {
            broadcasts: &session.broadcasts,
            main_room: session.player_room.as_deref(),
        };
        let pressed = session
            .lives
            .show_pips(ctx, session.player.as_mut(), &names);
        for (tile, action) in pressed {
            let key = session.lives.key_of(tile, session.player.as_ref());
            match action {
                PipAction::ToggleMute => {
                    let player = match tile {
                        Tile::Main => session.player.as_mut(),
                        Tile::Extra(id) => session.lives.extra_mut(id),
                    };
                    if let Some(player) = player {
                        player.toggle_mute();
                    }
                }
                PipAction::Back => {
                    if let Some(key) = key {
                        session.lives.bring_back(key);
                    }
                    Self::bring_up(ctx);
                    self.tucked = false;
                }
                PipAction::Close => {
                    if let Some(key) = key {
                        session.lives.bring_back(key);
                    }
                    close_tile(session, tile);
                }
            }
        }
    }

    /// A maximized window that goes fullscreen keeps its maximized size inside (Windows sends
    /// no resize), leaving a strip where the taskbar was, and covers the taskbar after. So it
    /// leaves maximized first and goes back to it on the way out.
    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        if on == self.fullscreen {
            return;
        }
        self.fullscreen = on;
        if on {
            self.maximized_before_fullscreen = ctx
                .input(|input| input.viewport().maximized)
                .unwrap_or(false);
            if self.maximized_before_fullscreen {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            if self.maximized_before_fullscreen {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
    }

    /// The window coming back into focus asks for the voice channel again.
    fn notice_focus(&mut self, ctx: &egui::Context) {
        let Some(session) = &mut self.session else {
            return;
        };
        let focused = ctx.input(|input| input.viewport().focused).unwrap_or(true);
        if focused
            && !session.was_focused
            && let Some(poller) = &session.poller
        {
            poller.refresh();
        }
        session.was_focused = focused;
    }

    fn show_logged_in(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(session) = &mut self.session else {
            return;
        };
        let servers = sidebar::build(session.voice.location(), &session.broadcasts);
        let wanted = session.selected_guild.as_ref();
        let selected = wanted
            .and_then(|guild| servers.iter().position(|server| &server.guild_id == guild))
            .or_else(|| (!servers.is_empty()).then_some(0));
        let transmit = place::transmit_place(&session.place_input());
        let watching = session.player.as_ref().and_then(|player| {
            let slot = player.watch.current()?.slot;
            Some((session.player_room.as_deref()?, slot))
        });
        let watched_name = watching.map(|(room_id, slot)| {
            session
                .broadcasts
                .iter()
                .find(|b| b.room_id == room_id && b.slot == slot)
                .and_then(|b| b.presenter_name.as_deref())
                .unwrap_or("Alguém")
        });
        // The lobby shows only once the relay let the user in, so nobody else sees it flash.
        let shown_place = session
            .place
            .as_ref()
            .filter(|place| place.kind != PlaceKind::Lobby || session.is_admin == Some(true));
        let also_watching = session.lives.watching();
        let can_add_live = 1 + also_watching.len() < lives::MAX_LIVES;
        let model = ShellModel {
            servers: &servers,
            selected,
            user: &session.login.user,
            voice: &session.voice,
            place: shown_place,
            transmit: transmit.as_ref(),
            watching,
            also_watching: &also_watching,
            can_add_live,
            watched_name,
            is_live: session.broadcasting.is_live(),
            audience: session.broadcasting.audience(),
            rooms: session.rooms.as_ref(),
            broadcasts: &session.broadcasts,
            compress_open: self.compress_open,
        };
        let output = shell::show(ui, rect, &model);
        drop(also_watching);
        if let Some(page) = output.page {
            compress_page::show(ui, page, &self.compress);
        }
        let mut stage_action = None;
        if let Some(area) = output.player {
            let names = Names {
                broadcasts: &session.broadcasts,
                main_room: session.player_room.as_deref(),
            };
            let mut stage_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
            let main = session.player.as_mut();
            stage_action =
                lives::show_stage(&mut stage_ui, area, main, &mut session.lives, &names, false);
        }
        if let Some(action) = output.action {
            self.shell_action(action);
        }
        if let Some(action) = stage_action {
            self.tile_action(ui.ctx(), action);
        }
        self.show_broadcasting(ui.ctx(), rect);
        self.show_update_offer(ui.ctx(), rect);
    }

    /// "Atualização pronta" when the app opens with an update already downloaded, after
    /// the Novidades: "Atualizar" installs it now, "Depois" asks again next launch.
    fn show_update_offer(&mut self, ctx: &egui::Context, area: Rect) {
        if self.whats_new.is_some() {
            return;
        }
        let Some(version) = self.update_offer.clone() else {
            return;
        };
        let text = format!(
            "A versão {version} da Janja já baixou. A Janja fecha, instala e abre de novo; se estiver transmitindo, a live acaba."
        );
        match dialog::confirm_as(
            ctx,
            area,
            "Atualização pronta",
            &text,
            ("Atualizar", dialog::ButtonKind::Primary),
            "Depois",
        ) {
            Some(true) => {
                self.update_offer = None;
                self.install_update(ctx);
            }
            Some(false) => self.update_offer = None,
            None => {}
        }
    }

    /// The Transmitir dialog and the leave question, over the logged-in layout.
    fn show_broadcasting(&mut self, ctx: &egui::Context, area: Rect) {
        let (Some(server), Some(session)) = (&self.server, &mut self.session) else {
            return;
        };
        let (known, here) = place::whereabouts(&session.place_input());
        session.broadcasting.where_you_are(&here, known);
        match session.player.as_mut().and_then(Player::take_control_choice) {
            Some(ControlChoice::Give { user_id, name }) => session.broadcasting.grant_remote(&user_id, &name),
            Some(ControlChoice::TakeBack) => session.broadcasting.take_remote_back(),
            None => {}
        }
        let connection = Connection {
            runtime: &self.runtime,
            events: &self.events,
            url: server.relay_socket_url(),
            user_id: session.login.user.id.clone(),
            token: session.login.session.clone(),
        };
        session.broadcasting.show(ctx, area, connection);
        if let Some(pair) = &mut self.pair
            && pair.show(ctx, area)
        {
            self.pair = None;
        }
        if let Some(whats_new) = &self.whats_new
            && whats_new.show(ctx, area)
        {
            self.whats_new = None;
        }
    }

    /// The poll answered: into the app (and the held login), or the app closes.
    fn finish_poll(&mut self, ctx: &egui::Context, outcome: vote_poll::Outcome) {
        self.poll = None;
        match outcome {
            vote_poll::Outcome::Pass => {
                if let Some(login) = self.pending_login.take() {
                    self.votes.remember(&login.user.id);
                    self.session = Some(Session::new(login));
                    self.start_session();
                }
            }
            vote_poll::Outcome::Close => self.quit(ctx),
        }
    }

    /// Other launches, the tray, the close button and the tray badge.
    fn follow_desktop(&mut self, ctx: &egui::Context) {
        for args in self.launches.take() {
            Self::bring_up(ctx);
            self.tucked = false;
            if let Some(link) = deep_link::find_transmit_link(&args) {
                self.pending_transmit = Some(link);
            }
        }
        let commands: Vec<TrayCommand> = self
            .tray_commands
            .as_ref()
            .map(|commands| commands.try_iter().collect())
            .unwrap_or_default();
        for command in commands {
            match command {
                TrayCommand::Open => {
                    Self::bring_up(ctx);
                    self.tucked = false;
                }
                TrayCommand::EndLive => {
                    if let Some(session) = &mut self.session {
                        session.broadcasting.end();
                    }
                }
                TrayCommand::Quit => self.quit(ctx),
            }
        }

        let live = self
            .session
            .as_ref()
            .is_some_and(|session| session.broadcasting.is_live());
        if ctx.input(|input| input.viewport().close_requested())
            && tray::hides_to_tray(live, self.quitting)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.tucked = true;
        }
        if let Some(tray) = &mut self.tray {
            tray.set_live(live);
        }

        // A janja:// link opens the Transmitir dialog once someone is logged in.
        if self.session.is_some()
            && self.poll.is_none()
            && let Some(link) = self.pending_transmit.take()
        {
            self.open_transmit_from_activity(link.room_id, link.guild_id);
        }
    }

    /// The window back on screen and in front (`showMainWindow`).
    fn bring_up(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// "Sair": a live ends first, so viewers see it stop, then the window closes.
    fn quit(&mut self, ctx: &egui::Context) {
        if let Some(session) = &mut self.session {
            session.broadcasting.end_now();
        }
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// "Reiniciar e instalar": like quitting, with the installer started first.
    fn install_update(&mut self, ctx: &egui::Context) {
        if let Some(session) = &mut self.session {
            session.broadcasting.end_now();
        }
        if self.updater.launch_installer() {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// A Windows notification; clicking it brings the window up.
    fn notify(&self, notice: Notice) {
        let ctx = &self.events.ctx;
        let (title, body) = match notice {
            Notice::Stopped(message) => ("Sua transmissão parou", message),
            Notice::Knock => {
                let minimized = ctx.input(|input| input.viewport().minimized.unwrap_or(false));
                if !minimized && !self.tucked {
                    return;
                }
                ("Alguém bateu na porta", "Abra a Janja para ver.".to_owned())
            }
        };
        let ctx = ctx.clone();
        toast::notify(title, &body, move || Self::bring_up(&ctx));
    }

    /// Tela cheia: only the player, over the whole window.
    fn show_fullscreen(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let leave = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let exit = TileAction::Stage(Tile::Main, StageAction::ToggleFullscreen);
        let action = match &mut self.session {
            Some(session) if session.player.is_some() || !session.lives.extras.is_empty() => {
                let names = Names {
                    broadcasts: &session.broadcasts,
                    main_room: session.player_room.as_deref(),
                };
                let main = session.player.as_mut();
                lives::show_stage(ui, rect, main, &mut session.lives, &names, true)
            }
            _ => Some(TileAction::Stage(Tile::Main, StageAction::ToggleFullscreen)),
        };
        if let Some(action) = action.or(leave.then_some(exit)) {
            self.tile_action(&ctx, action);
        }
    }
}

impl eframe::App for JanjaApp {
    /// Minimized, eframe runs only this: a remote-control prompt or bar still has to show,
    /// so news is read here and the ui pass is asked for while one is up.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        let remote = self
            .session
            .as_ref()
            .is_some_and(|session| session.broadcasting.needs_remote_windows());
        if remote {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_events();
        let ctx = ui.ctx().clone();
        self.show_pips(&ctx);
        self.follow_desktop(&ctx);
        self.notice_focus(&ctx);

        let window = ui.max_rect();
        let bar = Rect::from_min_max(
            window.min,
            pos2(window.right(), window.top() + theme::TITLEBAR_HEIGHT),
        );
        let content = Rect::from_min_max(pos2(window.left(), bar.bottom()), window.max);

        if self.fullscreen && self.session.is_some() {
            self.show_fullscreen(ui, window);
            return;
        }
        // Logged out (or the session ended) while in "Tela cheia".
        self.set_fullscreen(&ctx, false);
        if let Some(poll) = &mut self.poll {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content));
            if let Some(outcome) = poll.show(&mut child, content) {
                self.finish_poll(&ctx, outcome);
            }
        } else if self.session.is_some() {
            self.show_logged_in(ui, content);
        } else {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content));
            if let Some(action) =
                login::show(&mut child, content, &mut self.form, self.server.is_some())
            {
                self.login_action(action);
            }
        }
        chrome::title_bar(ui, bar);
        let update_right = bar.right() - 3.0 * update_control::BUTTON_WIDTH;
        let update_button = Rect::from_min_max(
            pos2(update_right - update_control::BUTTON_WIDTH, bar.top()),
            pos2(update_right, bar.bottom()),
        );
        match update_control::show(ui, update_button, &self.updater) {
            Some(UpdateAction::Install) => self.install_update(&ctx),
            Some(UpdateAction::History) => self.history_open = true,
            None => {}
        }
        if self.history_open && whats_new::show_history(&ctx, content) {
            self.history_open = false;
        }
        chrome::resize_edges(ui, window);
    }
}

/// "Fechar esta live": an extra one leaves the grid; the main one stops playing.
fn close_tile(session: &mut Session, tile: Tile) {
    match tile {
        Tile::Main => {
            if let Some(player) = &mut session.player {
                player.leave();
            }
        }
        Tile::Extra(id) => session.lives.close(id),
    }
}

/// Hands what was clicked in the voice UI to the voice session.
fn apply_voice_action(rooms: &mut VoiceSession, action: VoiceAction) {
    match action {
        VoiceAction::Create(name) => rooms.create_room(&name),
        VoiceAction::Join(room_id) => rooms.join_room(&room_id),
        VoiceAction::Leave => rooms.leave_room(),
        VoiceAction::Delete(room_id) => rooms.delete_room(&room_id),
        VoiceAction::SetEnabled(enabled) => rooms.set_enabled(enabled),
        VoiceAction::ToggleMute => rooms.toggle_mute(),
        VoiceAction::ToggleDeafen => rooms.toggle_deafen(),
        VoiceAction::SetNoise(on) => rooms.set_noise_suppression(on),
        VoiceAction::SetDevice(kind, id) => rooms.set_device(kind, &id),
        VoiceAction::SetInputGain(gain) => rooms.set_input_gain(gain),
        VoiceAction::SetSensitivity(db) => rooms.set_sensitivity(db),
        VoiceAction::SetUserVolume(user_id, volume) => rooms.set_user_volume(&user_id, volume),
        VoiceAction::ToggleMicTest => rooms.toggle_mic_test(),
        VoiceAction::TestOutput => rooms.test_output(),
        VoiceAction::OpenPanel(kind) => {
            if kind != crate::voice::devices::DeviceKind::Input {
                rooms.stop_test();
            }
            rooms.list_devices();
        }
        VoiceAction::ClosePanel => rooms.stop_test(),
        // Opening a live goes through the player.
        VoiceAction::PickLive { .. } => {}
    }
}
