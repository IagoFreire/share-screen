//! The window (main.ts + desktopApp.ts): the title bar, then the login screen or the
//! logged-in layout. Network work runs on the tokio runtime and comes back as `Event`s.

mod chrome;
mod dialog;
mod going_live;
mod login;
mod player_menus;
mod shell;
mod stage;
mod theme;
mod transmit;
mod transmit_settings;
mod voice_panel;
mod voice_rooms;
mod widgets;

use std::sync::{Arc, mpsc};

use eframe::egui::{self, Rect, pos2};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::auth::Login;
use crate::auth::loopback::login_with_discord;
use crate::auth::store::SessionStore;
use crate::lol::bridge::{self, BridgeConfig, BridgeHandle, Control};
use crate::paths::Paths;
use crate::place::{self, LivePlace, PlaceInput, PlaceKind, VoiceRoomSeat};
use crate::player::{HiddenWatch, MediaRouter, Player};
use crate::relay::ActiveBroadcast;
use crate::relay::room::{self, Endpoints, RoomConnection, RoomEvent, RoomTarget};
use crate::relay::voice::{self, VoiceEvent, VoicePoller, VoiceState};
use crate::server::{Server, origin_candidates};
use crate::sidebar;
use crate::voice::session::{self as voice_rooms_session, Outcome, VoiceSession};
use going_live::{Broadcasting, Connection, LiveEvent};
use login::{LoginAction, LoginForm};
use shell::{ShellAction, ShellModel};
use stage::StageAction;
use voice_rooms::VoiceAction;

enum Event {
    ServerReady(Server),
    LoginFinished(Result<Login, String>),
    Voice(VoiceEvent),
    /// From the room connection numbered `generation`; older ones are ignored.
    Room {
        generation: u64,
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
    /// An admin's "assistir oculto", remembered between runs.
    hidden: HiddenWatch,
    /// Waiting for the browser; sending on it (or dropping it) gives up.
    discord_cancel: Option<oneshot::Sender<()>>,
}

impl JanjaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, runtime: Handle, paths: Paths) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        let store = SessionStore::new(paths.session.clone());
        let hidden = HiddenWatch::load(paths.player_settings.clone());
        let (sender, receiver) = mpsc::channel();
        let events = Events {
            sender,
            ctx: cc.egui_ctx.clone(),
        };

        let ready = events.clone();
        runtime.spawn(async move {
            ready.send(Event::ServerReady(Server::pick(origin_candidates()).await));
        });

        Self {
            session: store.load().map(Session::new),
            runtime,
            paths,
            store,
            receiver,
            events,
            server: None,
            bridge: None,
            form: LoginForm::default(),
            fullscreen: false,
            hidden,
            discord_cancel: None,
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
                Event::Live { attempt, event } => {
                    if let Some(session) = &mut self.session {
                        session.broadcasting.on_event(attempt, event);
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
            .map(|session| session.login.session.clone());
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
            | RoomEvent::Disconnected => {}
        }
    }

    fn log_out(&mut self) {
        if let Err(error) = self.store.clear() {
            eprintln!("Clearing the login failed: {error}");
        }
        self.tell_bridge(None);
        self.session = None;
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
            ShellAction::SelectServer(guild_id) => {
                if let Some(session) = &mut self.session {
                    session.selected_guild = Some(guild_id);
                }
            }
            ShellAction::Logout => self.log_out(),
            ShellAction::Pick { room_id, slot } => self.pick(&room_id, slot),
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
            // "Conectar celular" (phase 6).
            ShellAction::ConnectPhone => {}
            ShellAction::Voice(VoiceAction::PickLive { room_id, slot }) => {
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

    fn stage_action(&mut self, ctx: &egui::Context, action: StageAction) {
        match action {
            StageAction::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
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
        let model = ShellModel {
            servers: &servers,
            selected,
            user: &session.login.user,
            voice: &session.voice,
            place: shown_place,
            transmit: transmit.as_ref(),
            watching,
            watched_name,
            is_live: session.broadcasting.is_live(),
            audience: session.broadcasting.audience(),
            rooms: session.rooms.as_ref(),
            broadcasts: &session.broadcasts,
        };
        let output = shell::show(ui, rect, &model);
        let mut stage_action = None;
        if let (Some(area), Some(player)) = (output.player, session.player.as_mut()) {
            let mut stage_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
            stage_action = stage::show(&mut stage_ui, area, player, false);
        }
        if let Some(action) = output.action {
            self.shell_action(action);
        }
        if let Some(action) = stage_action {
            self.stage_action(ui.ctx(), action);
        }
        self.show_broadcasting(ui.ctx(), rect);
    }

    /// The Transmitir dialog and the leave question, over the logged-in layout.
    fn show_broadcasting(&mut self, ctx: &egui::Context, area: Rect) {
        let (Some(server), Some(session)) = (&self.server, &mut self.session) else {
            return;
        };
        let (known, here) = place::whereabouts(&session.place_input());
        session.broadcasting.where_you_are(&here, known);
        let connection = Connection {
            runtime: &self.runtime,
            events: &self.events,
            url: server.relay_socket_url(),
            user_id: session.login.user.id.clone(),
            token: session.login.session.clone(),
        };
        session.broadcasting.show(ctx, area, connection);
    }

    /// Tela cheia: only the player, over the whole window.
    fn show_fullscreen(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let leave = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let action = match self.session.as_mut().and_then(|s| s.player.as_mut()) {
            Some(player) => stage::show(ui, rect, player, true),
            None => Some(StageAction::ToggleFullscreen),
        };
        if let Some(action) = action.or(leave.then_some(StageAction::ToggleFullscreen)) {
            self.stage_action(&ctx, action);
        }
    }
}

impl eframe::App for JanjaApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_events();
        let ctx = ui.ctx().clone();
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
        if self.session.is_some() {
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
        chrome::resize_edges(ui, window);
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
