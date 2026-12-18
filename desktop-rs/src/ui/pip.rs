//! Picture-in-picture: one live in a small borderless window of its own, always on top,
//! that can be dragged anywhere and resized from its edges. It draws by itself (a
//! deferred viewport), so the picture stays smooth while the main window is minimized
//! or tucked in the tray; its buttons come back to the main window as `PipAction`s.

use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Mesh, Rect, Sense, Ui, ViewportBuilder, ViewportCommand,
    ViewportId, pos2, vec2,
};

use super::chrome;
use super::stage::{self, BUTTON, ButtonLook, GAP, PLAYER_TEXT};
use super::theme::{self, Weight};
use super::video_paint;
use super::widgets::{Icon, paint_text};
use crate::player::Screen;

/// A 16:9 window, small enough to sit in a corner.
const START_SIZE: egui::Vec2 = egui::Vec2::new(480.0, 270.0);
const MIN_SIZE: egui::Vec2 = egui::Vec2::new(240.0, 135.0);
/// From the screen's bottom-right corner, clear of the taskbar.
const CORNER_MARGIN: egui::Vec2 = egui::Vec2::new(24.0, 72.0);
/// The buttons' strip along the top, shown while the pointer is over the window.
const BAR_HEIGHT: f32 = 48.0;
/// How close to the edge a press resizes rather than moves: a small window needs a
/// wider grip than the main one's.
const RESIZE_BORDER: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipAction {
    ToggleMute,
    /// "Voltar para a Janja": the live goes back to the main window.
    Back,
    /// Stop watching this live.
    Close,
}

/// What the window shows besides the picture, kept current by the main window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PipView {
    pub title: String,
    pub muted: bool,
    pub sound_disabled: bool,
    /// Instead of the picture, when there is none to show ("Somente áudio", …).
    pub message: Option<&'static str>,
}

#[derive(Default)]
struct Shared {
    view: Mutex<PipView>,
    actions: Mutex<Vec<PipAction>>,
}

impl Shared {
    fn push(&self, ctx: &egui::Context, action: PipAction) {
        if let Ok(mut actions) = self.actions.lock() {
            actions.push(action);
        }
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

pub struct PipWindow {
    id: ViewportId,
    screen: Arc<Screen>,
    shared: Arc<Shared>,
    builder: ViewportBuilder,
}

impl PipWindow {
    /// Opens it in the screen's bottom-right corner, showing `screen`.
    pub fn open(ctx: &egui::Context, screen: Arc<Screen>) -> Self {
        let id = ViewportId::from_hash_of(("janja-pip", screen.key()));
        screen.set_window(Some(id));
        let builder = ViewportBuilder::default()
            .with_title("Janja")
            .with_inner_size(START_SIZE)
            .with_min_inner_size(MIN_SIZE)
            .with_decorations(false)
            .with_resizable(true)
            .with_always_on_top()
            .with_taskbar(false);
        let builder = match ctx.input(|input| input.viewport().monitor_size) {
            Some(monitor) => {
                let corner = monitor - START_SIZE - CORNER_MARGIN;
                builder.with_position(pos2(corner.x.max(0.0), corner.y.max(0.0)))
            }
            None => builder,
        };
        Self {
            id,
            screen,
            shared: Arc::new(Shared::default()),
            builder,
        }
    }

    /// Whose picture it shows (the player's key).
    pub fn key(&self) -> u64 {
        self.screen.key()
    }

    /// Keeps the window open; called on every pass of the main window while it should be.
    pub fn show(&self, ctx: &egui::Context, view: PipView) {
        if let Ok(mut shown) = self.shared.view.lock() {
            *shown = view;
        }
        let screen = Arc::clone(&self.screen);
        let shared = Arc::clone(&self.shared);
        ctx.show_viewport_deferred(self.id, self.builder.clone(), move |ui, _class| {
            draw(ui, &screen, &shared);
        });
    }

    /// The buttons pressed since the last call.
    pub fn take_actions(&self) -> Vec<PipAction> {
        self.shared
            .actions
            .lock()
            .map(|mut actions| std::mem::take(&mut *actions))
            .unwrap_or_default()
    }
}

impl Drop for PipWindow {
    fn drop(&mut self) {
        self.screen.set_window(None);
    }
}

fn draw(ui: &mut Ui, screen: &Screen, shared: &Shared) {
    let ctx = ui.ctx().clone();
    let window = ui.max_rect();
    let view = shared
        .view
        .lock()
        .map(|view| view.clone())
        .unwrap_or_default();
    ui.painter()
        .rect_filled(window, CornerRadius::ZERO, Color32::BLACK);

    match (view.message, screen.picture()) {
        (None, Some(picture)) => {
            let size = vec2(picture.width as f32, picture.height as f32);
            let scale = (window.width() / size.x).min(window.height() / size.y);
            let shown = Rect::from_center_size(window.center(), size * scale);
            video_paint::paint(ui.painter(), shown, screen.key(), picture.upload);
        }
        (message, _) => {
            ui.painter().text(
                window.center(),
                Align2::CENTER_CENTER,
                message.unwrap_or("Carregando a live…"),
                theme::font(14.0, Weight::Regular),
                PLAYER_TEXT,
            );
        }
    }

    // Anywhere but the buttons moves the window; a double click sends it back.
    let body = ui.interact(
        window,
        ui.scope_id().with("pip-body"),
        Sense::click_and_drag(),
    );
    // A press on the border resizes instead (chrome::resize_edges below): moving the
    // window as well would cancel that resize.
    let on_border = ctx
        .input(|input| input.pointer.press_origin())
        .is_some_and(|origin| chrome::edge_at(window, origin, RESIZE_BORDER).is_some());
    if body.drag_started() && !on_border {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if body.double_clicked() {
        shared.push(&ctx, PipAction::Back);
    }
    if ctx.input(|input| input.viewport().close_requested()) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        shared.push(&ctx, PipAction::Back);
    }

    let over = ctx.input(|input| input.pointer.has_pointer());
    let shown = ctx.animate_bool_with_time(ui.scope_id().with("pip-bar"), over, 0.18);
    if shown > 0.0 {
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(window));
        bar_ui.set_opacity(shown);
        if let Some(action) = bar(&mut bar_ui, window, &view) {
            shared.push(&ctx, action);
        }
    }
    chrome::resize_edges_within(ui, window, RESIZE_BORDER);
}

/// The title and the buttons along the top, over a fading shadow.
fn bar(ui: &mut Ui, window: Rect, view: &PipView) -> Option<PipAction> {
    let strip = Rect::from_min_size(window.min, vec2(window.width(), BAR_HEIGHT));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(strip.left_top(), Color32::from_black_alpha(190));
    mesh.colored_vertex(strip.right_top(), Color32::from_black_alpha(190));
    mesh.colored_vertex(strip.left_bottom(), Color32::TRANSPARENT);
    mesh.colored_vertex(strip.right_bottom(), Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    ui.painter().add(mesh);

    let center_y = strip.top() + 8.0 + BUTTON.y / 2.0;
    let mut right = strip.right() - 8.0;
    let mut place = || {
        let rect = Rect::from_center_size(pos2(right - BUTTON.x / 2.0, center_y), BUTTON);
        right = rect.left() - GAP;
        rect
    };
    let close = place();
    let back = place();
    let mute = place();
    let mut action = None;
    let look = ButtonLook::Plain;
    if stage::icon_button(ui, close, "pip-close", Icon::Close, "Fechar a live", look) {
        action = Some(PipAction::Close);
    }
    let (icon, tip) = (Icon::PictureInPicture, "Voltar para a Janja");
    if stage::icon_button(ui, back, "pip-back", icon, tip, look) {
        action = Some(PipAction::Back);
    }
    let (icon, look) = match (view.sound_disabled, view.muted) {
        (true, _) => (Icon::Muted, ButtonLook::Disabled),
        (false, true) => (Icon::Muted, ButtonLook::Off),
        (false, false) => (Icon::Volume, ButtonLook::Plain),
    };
    if stage::icon_button(ui, mute, "pip-mute", icon, "Mudo", look) {
        action = Some(PipAction::ToggleMute);
    }
    paint_text(
        ui,
        pos2(strip.left() + 12.0, center_y),
        Align2::LEFT_CENTER,
        &view.title,
        theme::font(13.0, Weight::Semibold),
        PLAYER_TEXT,
        (mute.left() - 8.0 - strip.left() - 12.0).max(0.0),
    );
    action
}
