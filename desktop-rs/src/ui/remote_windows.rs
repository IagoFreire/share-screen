//! The presenter's side of remote control: the request prompt ("Fulano quer controlar seu
//! PC") and, while someone is in control, the bar that can't be closed ("Tomar de volta").
//! Both are windows of their own, always on top, like the PiP, so they show over a game
//! and while the main window is minimized.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Button, Color32, CornerRadius, RichText, Sense, Ui, ViewportBuilder, ViewportId,
    pos2, vec2,
};

use super::theme::{self, Weight};
use crate::remote::ControlState;
use crate::remote::area::ScreenRect;
use crate::remote::injector::{Area, area_rect};

/// How long Permitir stays disabled, so a key or click meant for a game can't grant it.
const ALLOW_DELAY: Duration = Duration::from_secs(1);
const PROMPT_SIZE: egui::Vec2 = egui::Vec2::new(400.0, 150.0);
const BAR_SIZE: egui::Vec2 = egui::Vec2::new(560.0, 44.0);
const UNKNOWN: &str = "Alguém";

pub fn allow_enabled(shown_at: Instant, now: Instant) -> bool {
    now.duration_since(shown_at) >= ALLOW_DELAY
}

#[derive(Debug, Clone, PartialEq)]
pub enum RemoteAction {
    Answer { user_id: String, allow: bool },
    TakeBack,
    /// Where the bar is on screen, in physical pixels, so the controller can't click it.
    Blocked(Option<ScreenRect>),
}

struct Request {
    user_id: String,
    name: String,
    shown_at: Instant,
}

struct Active {
    name: String,
    area: Area,
    told_blocked: bool,
}

#[derive(Default)]
pub struct RemoteUi {
    request: Option<Request>,
    active: Option<Active>,
    actions: Arc<Mutex<Vec<RemoteAction>>>,
}

impl RemoteUi {
    pub fn on_requested(&mut self, user_id: String, name: Option<String>, now: Instant) {
        let name = name.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| UNKNOWN.into());
        self.request = Some(Request { user_id, name, shown_at: now });
    }

    pub fn on_state(&mut self, state: &ControlState, user_id: &str, area: Area) {
        let asked = self.request.as_ref().filter(|request| request.user_id == user_id);
        match state {
            ControlState::Pending => {}
            ControlState::Active => {
                let name = asked.map_or_else(|| UNKNOWN.into(), |request| request.name.clone());
                self.request = None;
                self.active = Some(Active { name, area, told_blocked: false });
            }
            ControlState::Ended(_) => {
                if asked.is_some() {
                    self.request = None;
                }
                self.active = None;
            }
        }
    }

    /// A prompt or the bar is up: they must be drawn even while the main window is
    /// minimized, where eframe skips the app's ui pass.
    pub fn needs_windows(&self) -> bool {
        self.request.is_some() || self.active.is_some()
    }

    /// The live ended: nothing to ask or show anymore.
    pub fn clear(&mut self) {
        self.request = None;
        self.active = None;
    }

    #[cfg(test)]
    pub fn prompt_name(&self) -> Option<&str> {
        self.request.as_ref().map(|request| request.name.as_str())
    }

    #[cfg(test)]
    pub fn controller_name(&self) -> Option<&str> {
        self.active.as_ref().map(|active| active.name.as_str())
    }

    /// Keeps the windows open while they should be; what was pressed since last time.
    pub fn show(&mut self, ctx: &egui::Context) -> Vec<RemoteAction> {
        if let Some(request) = &self.request {
            self.show_prompt(ctx, request.user_id.clone(), request.name.clone(), request.shown_at);
        }
        let mut actions: Vec<RemoteAction> =
            self.actions.lock().map(|mut queued| std::mem::take(&mut *queued)).unwrap_or_default();
        if let Some(active) = &mut self.active {
            let (position, blocked) = bar_place(ctx, active.area);
            if !active.told_blocked {
                active.told_blocked = true;
                actions.push(RemoteAction::Blocked(blocked));
            }
            show_bar(ctx, position, active.name.clone(), Arc::clone(&self.actions));
        }
        if actions.iter().any(|action| matches!(action, RemoteAction::Answer { .. })) {
            self.request = None;
        }
        actions
    }

    fn show_prompt(&self, ctx: &egui::Context, user_id: String, name: String, shown_at: Instant) {
        let monitor = ctx.input(|input| input.viewport().monitor_size).unwrap_or(vec2(1280.0, 720.0));
        let builder = ViewportBuilder::default()
            .with_title("Janja — controle remoto")
            .with_inner_size(PROMPT_SIZE)
            .with_position(pos2(((monitor.x - PROMPT_SIZE.x) / 2.0).max(0.0), 80.0))
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_active(false)
            .with_taskbar(true);
        let actions = Arc::clone(&self.actions);
        let root = ctx.clone();
        ctx.show_viewport_deferred(ViewportId::from_hash_of("janja-remote-prompt"), builder, move |ui, _| {
            draw_prompt(ui, &user_id, &name, shown_at, &actions, &root);
        });
    }
}

fn push(actions: &Mutex<Vec<RemoteAction>>, root: &egui::Context, action: RemoteAction) {
    if let Ok(mut queued) = actions.lock() {
        queued.push(action);
    }
    root.request_repaint_of(ViewportId::ROOT);
}

fn panel(ui: &Ui) {
    ui.painter().rect_filled(ui.max_rect(), CornerRadius::same(8), theme::BG_PANEL);
}

fn draw_prompt(
    ui: &mut Ui,
    user_id: &str,
    name: &str,
    shown_at: Instant,
    actions: &Mutex<Vec<RemoteAction>>,
    root: &egui::Context,
) {
    panel(ui);
    let rect = ui.max_rect().shrink(18.0);
    let painter = ui.painter();
    painter.text(rect.left_top(), Align2::LEFT_TOP, format!("{name} quer controlar seu PC"),
        theme::font(17.0, Weight::Bold), theme::TEXT);
    painter.text(rect.left_top() + vec2(0.0, 30.0), Align2::LEFT_TOP,
        "Essa pessoa vai poder usar seu mouse e teclado\nna área transmitida.",
        theme::font(14.0, Weight::Regular), theme::TEXT_MUTED);
    let enabled = allow_enabled(shown_at, Instant::now());
    if !enabled {
        ui.ctx().request_repaint_after(ALLOW_DELAY);
    }
    let size = vec2(110.0, 34.0);
    let allow = egui::Rect::from_min_size(rect.right_bottom() - size, size);
    let refuse = allow.translate(vec2(-(size.x + 10.0), 0.0));
    // Mouse only: no default button, and Enter or Space do nothing here.
    let refused = ui.put(refuse, Button::new(RichText::new("Recusar").color(theme::TEXT))
        .fill(theme::BG_RAISED)).clicked();
    let allowed = ui.add_enabled_ui(enabled, |ui| {
        ui.put(allow, Button::new(RichText::new("Permitir").color(Color32::WHITE)).fill(theme::BLURPLE))
    }).inner.clicked();
    if refused || allowed {
        push(actions, root, RemoteAction::Answer { user_id: user_id.to_owned(), allow: allowed && !refused });
    }
}

/// The bar's top-left in points, and its rectangle on screen in physical pixels.
fn bar_place(ctx: &egui::Context, area: Area) -> (egui::Pos2, Option<ScreenRect>) {
    let scale = ctx.pixels_per_point();
    let Some(screen) = area_rect(area) else {
        return (pos2(100.0, 8.0), None);
    };
    let center_x = (screen.left + screen.right) as f32 / 2.0 / scale;
    let position = pos2(center_x - BAR_SIZE.x / 2.0, screen.top as f32 / scale + 8.0);
    let blocked = ScreenRect {
        left: (position.x * scale) as i32,
        top: (position.y * scale) as i32,
        right: ((position.x + BAR_SIZE.x) * scale).ceil() as i32,
        bottom: ((position.y + BAR_SIZE.y) * scale).ceil() as i32,
    };
    (position, Some(blocked))
}

fn show_bar(ctx: &egui::Context, position: egui::Pos2, name: String, actions: Arc<Mutex<Vec<RemoteAction>>>) {
    let builder = ViewportBuilder::default()
        .with_title("Janja — controle remoto ativo")
        .with_inner_size(BAR_SIZE)
        .with_position(position)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_active(false)
        .with_close_button(false)
        .with_taskbar(false);
    let root = ctx.clone();
    ctx.show_viewport_deferred(ViewportId::from_hash_of("janja-remote-bar"), builder, move |ui, _| {
        ui.painter().rect_filled(ui.max_rect(), CornerRadius::same(8), theme::RED_ACTIVE);
        let rect = ui.max_rect().shrink2(vec2(14.0, 6.0));
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER,
            format!("{name} está controlando seu PC · Ctrl+Alt+Esc corta"),
            theme::font(14.0, Weight::Semibold), Color32::WHITE);
        let size = vec2(130.0, rect.height());
        let button = egui::Rect::from_min_size(rect.right_top() - vec2(size.x, 0.0), size);
        let take_back = ui.put(button, Button::new(RichText::new("Tomar de volta").color(theme::TEXT))
            .fill(theme::BG_DEEP)).interact(Sense::click());
        if take_back.clicked() {
            push(&actions, &root, RemoteAction::TakeBack);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn permitir_works_only_a_second_after_the_prompt_shows() {
        let shown = Instant::now();
        assert!(!allow_enabled(shown, shown + Duration::from_millis(999)));
        assert!(allow_enabled(shown, shown + Duration::from_millis(1000)));
    }

    #[test]
    fn remembers_who_asked_until_it_ends() {
        let mut ui = RemoteUi::default();
        ui.on_requested("7".into(), Some("Ana".into()), Instant::now());
        assert_eq!(ui.prompt_name(), Some("Ana"));
        ui.on_state(&ControlState::Active, "7", Area::Monitor(1));
        assert_eq!(ui.prompt_name(), None);
        assert_eq!(ui.controller_name(), Some("Ana"));
        ui.on_state(&ControlState::Ended("released".into()), "7", Area::Monitor(1));
        assert_eq!(ui.controller_name(), None);

        ui.on_requested("8".into(), None, Instant::now());
        assert_eq!(ui.prompt_name(), Some("Alguém"));
        ui.on_state(&ControlState::Ended("expired".into()), "8", Area::Monitor(1));
        assert_eq!(ui.prompt_name(), None);
    }

    #[test]
    fn needs_its_windows_drawn_while_asked_or_in_control() {
        let mut ui = RemoteUi::default();
        assert!(!ui.needs_windows());
        ui.on_requested("7".into(), None, Instant::now());
        assert!(ui.needs_windows());
        ui.on_state(&ControlState::Active, "7", Area::Monitor(1));
        assert!(ui.needs_windows());
        ui.on_state(&ControlState::Ended("released".into()), "7", Area::Monitor(1));
        assert!(!ui.needs_windows());
    }
}
