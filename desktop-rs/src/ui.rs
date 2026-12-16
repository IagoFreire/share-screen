//! The window: the login screen and, once logged in, the home screen. Work that waits on
//! the network runs on the tokio runtime and comes back as an `Event`.

use std::sync::mpsc;

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, vec2};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::auth::Login;
use crate::auth::loopback::login_with_discord;
use crate::auth::store::SessionStore;
use crate::lol::bridge::{self, BridgeConfig, BridgeHandle, Control};
use crate::paths::Paths;
use crate::server::{Server, origin_candidates};

// The Discord-like palette the phone app and the Electron page use.
const BG: Color32 = Color32::from_rgb(0x1e, 0x1f, 0x22);
const SURFACE: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
const RAISED: Color32 = Color32::from_rgb(0x38, 0x3a, 0x40);
const BLURPLE: Color32 = Color32::from_rgb(0x58, 0x65, 0xf2);
const GREEN: Color32 = Color32::from_rgb(0x23, 0xa5, 0x5a);
const RED: Color32 = Color32::from_rgb(0xfa, 0x77, 0x7c);
const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf3, 0xf5);
const MUTED: Color32 = Color32::from_rgb(0xb5, 0xba, 0xc1);
const DIM: Color32 = Color32::from_rgb(0x80, 0x84, 0x8e);

const CARD_WIDTH: f32 = 360.0;

enum Event {
    ServerReady(Server),
    LoginFinished(Result<Login, String>),
}

/// Where the login screen stands.
#[derive(Default)]
struct LoginForm {
    /// Waiting for the browser; sending on it (or dropping it) gives up.
    discord_wait: Option<oneshot::Sender<()>>,
    code_busy: bool,
    code_open: bool,
    code: String,
    error: String,
}

pub struct JanjaApp {
    runtime: Handle,
    paths: Paths,
    store: SessionStore,
    events: mpsc::Receiver<Event>,
    sender: mpsc::Sender<Event>,
    server: Option<Server>,
    login: Option<Login>,
    bridge: Option<BridgeHandle>,
    form: LoginForm,
}

impl JanjaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, runtime: Handle, paths: Paths) -> Self {
        apply_theme(&cc.egui_ctx);
        let store = SessionStore::new(paths.session.clone());
        let login = store.load();
        let (sender, events) = mpsc::channel();

        let ready = sender.clone();
        let ctx = cc.egui_ctx.clone();
        runtime.spawn(async move {
            let server = Server::pick(origin_candidates()).await;
            let _ = ready.send(Event::ServerReady(server));
            ctx.request_repaint();
        });

        Self {
            runtime,
            paths,
            store,
            events,
            sender,
            server: None,
            login,
            bridge: None,
            form: LoginForm::default(),
        }
    }

    fn handle_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::ServerReady(server) => {
                    let config = BridgeConfig {
                        relay_url: server.lol_socket_url(),
                        settings_path: self.paths.lol_settings.clone(),
                        history_path: self.paths.lol_history.clone(),
                    };
                    let _guard = self.runtime.enter();
                    self.bridge = Some(bridge::spawn(
                        config,
                        self.login.as_ref().map(|login| login.session.clone()),
                    ));
                    self.server = Some(server);
                }
                Event::LoginFinished(result) => {
                    self.form.discord_wait = None;
                    self.form.code_busy = false;
                    match result {
                        Ok(login) => self.logged_in(login),
                        Err(message) => self.form.error = message,
                    }
                }
            }
        }
    }

    fn logged_in(&mut self, login: Login) {
        if let Err(error) = self.store.save(&login) {
            eprintln!("Saving the login failed: {error}");
        }
        self.tell_bridge(Some(login.session.clone()));
        self.form = LoginForm::default();
        self.login = Some(login);
    }

    fn log_out(&mut self) {
        if let Err(error) = self.store.clear() {
            eprintln!("Clearing the login failed: {error}");
        }
        self.tell_bridge(None);
        self.login = None;
    }

    fn tell_bridge(&self, session: Option<String>) {
        if let Some(bridge) = &self.bridge {
            let _ = bridge.control.send(Control::Session(session));
        }
    }

    /// Runs `work` on the runtime and delivers its result as a LoginFinished event.
    fn run_login<F>(&self, ctx: &egui::Context, work: F)
    where
        F: std::future::Future<Output = Result<Login, String>> + Send + 'static,
    {
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        self.runtime.spawn(async move {
            let _ = sender.send(Event::LoginFinished(work.await));
            ctx.request_repaint();
        });
    }

    fn start_discord_login(&mut self, ctx: &egui::Context) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let (cancel, cancelled) = oneshot::channel();
        self.form.discord_wait = Some(cancel);
        self.form.error.clear();
        self.run_login(
            ctx,
            async move { login_with_discord(&server, cancelled).await },
        );
    }

    fn start_code_login(&mut self, ctx: &egui::Context) {
        let Some(server) = self.server.clone() else {
            return;
        };
        self.form.code_busy = true;
        self.form.error.clear();
        let code = self.form.code.clone();
        self.run_login(ctx, async move { server.login_with_code(&code).await });
    }

    fn login_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        centered_card(ui, |ui| {
            ui.label(
                RichText::new("Bem-vindo à Janja")
                    .size(24.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Entre com sua conta do Discord para assistir e transmitir lives no seu canal de voz.")
                    .color(MUTED),
            );
            ui.add_space(18.0);

            let waiting = self.form.discord_wait.is_some();
            let ready = self.server.is_some();
            let label = if !ready {
                "Conectando ao servidor…"
            } else if waiting {
                "Continue no navegador…"
            } else {
                "Entrar com Discord"
            };
            if ui
                .add_enabled(ready && !waiting, primary_button(label))
                .clicked()
            {
                self.start_discord_login(&ctx);
            }
            if waiting
                && ui.add(link_button("Cancelar e tentar de novo")).clicked()
                && let Some(cancel) = self.form.discord_wait.take()
            {
                let _ = cancel.send(());
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("O login abre no seu navegador e você volta para cá em seguida.")
                    .size(12.0)
                    .color(DIM),
            );

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);
            self.code_form(ui, &ctx);

            if !self.form.error.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(&self.form.error).color(RED));
            }
        });
    }

    fn code_form(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.form.code_open {
            if ui.add(link_button("Entrar com código")).clicked() {
                self.form.code_open = true;
            }
            return;
        }
        ui.label(
            RichText::new("Na atividade do Discord ou no app do celular, toque no ícone de celular, gere um código e digite aqui:")
                .size(12.0)
                .color(DIM),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.form.code)
                .hint_text("000 000")
                .char_limit(7)
                .desired_width(120.0)
                .font(egui::FontId::monospace(18.0));
            let response = ui.add(field);
            let submitted =
                response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let enabled = !self.form.code_busy && self.server.is_some();
            if (ui.add_enabled(enabled, primary_button("Entrar")).clicked() || submitted) && enabled
            {
                self.start_code_login(ctx);
            }
        });
    }

    fn home_screen(&mut self, ui: &mut egui::Ui) {
        let Some(login) = self.login.clone() else {
            return;
        };
        egui::Frame::new()
            .fill(SURFACE)
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(login.user.display_name())
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(link_button("Sair")).clicked() {
                            self.log_out();
                        }
                    });
                });
            });
        ui.add_space(16.0);
        egui::Frame::new().inner_margin(Margin::symmetric(16, 0)).show(ui, |ui| {
            self.lol_card(ui);
            ui.add_space(12.0);
            ui.label(RichText::new("Canais de voz, lives e transmissão chegam nas próximas fases do Janja em Rust.").color(DIM));
        });
    }

    fn lol_card(&self, ui: &mut egui::Ui) {
        let status = self
            .bridge
            .as_ref()
            .and_then(|bridge| bridge.status.lock().ok().map(|status| status.clone()));
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("LEAGUE OF LEGENDS")
                    .size(12.0)
                    .strong()
                    .color(MUTED),
            );
            ui.add_space(6.0);
            let (title, color) = match &status {
                Some(status) if status.lol.client_open => (phase_title(&status.lol.phase), TEXT),
                _ => ("LoL fechado".to_owned(), MUTED),
            };
            ui.label(RichText::new(title).size(18.0).strong().color(color));
            let phone = match &status {
                Some(status) if status.relay_connected => {
                    ("Celular pode acompanhar e controlar daqui", GREEN)
                }
                _ => ("Sem conexão com o servidor: o celular não vê o LoL", RED),
            };
            ui.label(RichText::new(phone.0).color(phone.1));
            if status.as_ref().is_some_and(|status| status.lol.auto_accept) {
                ui.label(RichText::new("Aceitar automaticamente: ligado").color(MUTED));
            }
        });
    }
}

impl eframe::App for JanjaApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_events();
        egui::Frame::new().fill(BG).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if self.login.is_some() {
                self.home_screen(ui);
            } else {
                self.login_screen(ui);
            }
        });
        // The LoL status changes on its own; look again every second.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }
}

/// The League client's phase, as the phone names it.
fn phase_title(phase: &str) -> String {
    match phase {
        "None" => "No menu",
        "Lobby" => "No lobby",
        "Matchmaking" => "Procurando partida",
        "ReadyCheck" => "Partida encontrada",
        "ChampSelect" => "Seleção de campeões",
        "GameStart" => "Carregando o jogo",
        "InProgress" => "Em partida",
        "EndOfGame" => "Fim de jogo",
        other => other,
    }
    .to_owned()
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = BG;
    visuals.selection.bg_fill = BLURPLE;
    visuals.widgets.inactive.weak_bg_fill = RAISED;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals.override_text_color = Some(TEXT);
    ctx.set_visuals(visuals);
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(20))
}

/// A card in the middle of the window, like the Electron login screen.
fn centered_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let top = (ui.available_height() * 0.18).max(24.0);
    ui.add_space(top);
    ui.vertical_centered(|ui| {
        ui.set_max_width(CARD_WIDTH + 40.0);
        card_frame()
            .stroke(Stroke::new(1.0, RAISED))
            .show(ui, |ui| {
                ui.set_width(CARD_WIDTH);
                ui.vertical_centered(add);
            });
    });
}

fn primary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(label.to_owned())
            .size(15.0)
            .strong()
            .color(Color32::WHITE),
    )
    .fill(BLURPLE)
    .min_size(vec2(120.0, 38.0))
    .corner_radius(CornerRadius::same(6))
}

fn link_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.to_owned()).size(13.0).color(MUTED)).frame(false)
}
