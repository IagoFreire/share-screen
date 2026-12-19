//! The title bar's update button (updateControl.ts + .css), like Discord's: green once an
//! update has downloaded; it opens a small panel with the installed version, "Procurar
//! atualizações", the download's progress and "Reiniciar e instalar".

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Rect, Sense, Shadow, Stroke, Ui, pos2, vec2,
};

use super::dialog;
use super::theme::{self, Weight};
use super::widgets::{Icon, paint_icon};
use crate::update::{UpdateStatus, Updater, VERSION};

pub const BUTTON_WIDTH: f32 = 46.0;
const ICON_SIZE: f32 = 16.0;
const PANEL_WIDTH: f32 = 264.0;
const PADDING: f32 = 14.0;
const GAP: f32 = 10.0;
const ACTION_HEIGHT: f32 = 32.0;
const BAR_HEIGHT: f32 = 6.0;
const READY_HOVER: Color32 = Color32::from_rgb(0x1f, 0x8f, 0x4e);
/// `desk-update-bob`: 2px down and back, every 1.2 s.
const BOB_SECONDS: f64 = 1.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateAction {
    Install,
    /// "Histórico de atualizações": every version's notes.
    History,
}

/// What was clicked in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelClick {
    Action,
    History,
}

const HISTORY_LABEL: &str = "Histórico de atualizações";
const HISTORY_HEIGHT: f32 = 28.0;

pub fn describe(status: &UpdateStatus) -> String {
    match status {
        UpdateStatus::Idle => "Veja se já tem uma versão nova da Janja.".into(),
        UpdateStatus::Checking => "Procurando atualizações…".into(),
        UpdateStatus::UpToDate => "Você está na versão mais recente.".into(),
        UpdateStatus::Downloading { version, percent } => {
            format!("Baixando a versão {version}… {percent}%")
        }
        UpdateStatus::Ready { version } => format!(
            "A versão {version} já baixou. Reinicie para instalar; se estiver transmitindo, a live acaba."
        ),
        UpdateStatus::Unsupported => "Atualizações só funcionam no app instalado.".into(),
        UpdateStatus::Error(message) => message.clone(),
    }
}

pub fn button_label(status: &UpdateStatus) -> String {
    match status {
        UpdateStatus::Ready { .. } => "Atualização pronta: reiniciar e instalar".into(),
        UpdateStatus::Downloading { percent, .. } => {
            format!("Baixando atualização ({percent}%)")
        }
        _ => "Verificar atualizações".into(),
    }
}

/// The panel's button: its label, and whether it can be pressed.
fn action(status: &UpdateStatus) -> Option<(&'static str, bool)> {
    match status {
        UpdateStatus::Unsupported => None,
        UpdateStatus::Ready { .. } => Some(("Reiniciar e instalar", true)),
        UpdateStatus::Checking => Some(("Procurando…", false)),
        UpdateStatus::Downloading { .. } => Some(("Baixando…", false)),
        _ => Some(("Procurar atualizações", true)),
    }
}

fn open_id() -> Id {
    Id::NULL.with("update-panel-open")
}

/// Draws the button at `button` (in the title bar) and, when open, its panel.
pub fn show(ui: &mut Ui, button: Rect, updater: &Updater) -> Option<UpdateAction> {
    let ctx = ui.ctx().clone();
    let status = updater.status();
    let mut open = ctx.data(|data| data.get_temp::<bool>(open_id()).unwrap_or(false));
    let response = ui
        .interact(button, ui.scope_id().with("update-button"), Sense::click())
        .on_hover_text(button_label(&status));
    if response.hovered() {
        ui.painter()
            .rect_filled(button, 0.0, Color32::from_white_alpha(20));
    }
    let ready = matches!(status, UpdateStatus::Ready { .. });
    let busy = matches!(
        status,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. }
    );
    let color = if ready {
        theme::GREEN
    } else if response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    let mut glyph = Rect::from_center_size(button.center(), vec2(ICON_SIZE, ICON_SIZE));
    if busy {
        let phase = (ctx.input(|input| input.time) / BOB_SECONDS).fract();
        let wave = (0.5 - 0.5 * (phase * std::f64::consts::TAU).cos()) as f32;
        glyph = glyph.translate(vec2(0.0, 2.0 * wave));
        ctx.request_repaint();
    }
    paint_icon(ui, Icon::Download, glyph, color);
    if response.clicked() {
        open = !open;
    }

    let mut chosen = None;
    if open {
        let panel = panel_rect(ui, button, &status);
        let pressed_outside = ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !panel.contains(pos) && !button.contains(pos))
        });
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if pressed_outside || escape {
            open = false;
        } else {
            match paint_panel(&ctx, panel, &status) {
                Some(PanelClick::Action) if ready => chosen = Some(UpdateAction::Install),
                Some(PanelClick::Action) => updater.check(),
                Some(PanelClick::History) => {
                    open = false;
                    chosen = Some(UpdateAction::History);
                }
                None => {}
            }
        }
    }
    ctx.data_mut(|data| data.insert_temp(open_id(), open));
    chosen
}

fn text_height(ui: &Ui, status: &UpdateStatus) -> f32 {
    dialog::wrapped(
        ui,
        &describe(status),
        13.0,
        theme::TEXT_MUTED,
        PANEL_WIDTH - 2.0 * PADDING,
        18.2,
    )
    .size()
    .y
}

/// 6px under the bar, its right edge 6px in from the button's.
fn panel_rect(ui: &Ui, button: Rect, status: &UpdateStatus) -> Rect {
    let mut height = PADDING + 20.0 + GAP + text_height(ui, status) + PADDING;
    if matches!(status, UpdateStatus::Downloading { .. }) {
        height += GAP + BAR_HEIGHT;
    }
    if action(status).is_some() {
        height += GAP + ACTION_HEIGHT;
    }
    height += GAP / 2.0 + HISTORY_HEIGHT;
    let right = button.right() - 6.0;
    Rect::from_min_size(
        pos2(right - PANEL_WIDTH, button.bottom() + 6.0),
        vec2(PANEL_WIDTH, height),
    )
}

/// Returns what was clicked: the panel's button or "Histórico de atualizações".
fn paint_panel(ctx: &egui::Context, rect: Rect, status: &UpdateStatus) -> Option<PanelClick> {
    egui::Area::new(Id::NULL.with("update-panel"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .movable(false)
        .show(ctx, |ui| {
            ui.interact(rect, ui.scope_id().with("panel"), Sense::click());
            let painter = ui.painter();
            let shadow = Shadow {
                offset: [0, 12],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(128),
            };
            painter.add(shadow.as_shape(rect, CornerRadius::same(8)));
            painter.rect_filled(rect, CornerRadius::same(8), theme::BG_DEEP);
            painter.rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0, Color32::from_white_alpha(15)),
                egui::StrokeKind::Outside,
            );
            let inner = rect.shrink(PADDING);
            let mut top = inner.top();
            painter.text(
                pos2(inner.left(), top + 10.0),
                Align2::LEFT_CENTER,
                "Atualizações",
                theme::font(15.0, Weight::Bold),
                theme::TEXT,
            );
            painter.text(
                pos2(inner.right(), top + 11.0),
                Align2::RIGHT_CENTER,
                format!("versão {VERSION}"),
                theme::font(12.0, Weight::Regular),
                theme::TEXT_DIM,
            );
            top += 20.0 + GAP;
            let text = dialog::wrapped(
                ui,
                &describe(status),
                13.0,
                theme::TEXT_MUTED,
                inner.width(),
                18.2,
            );
            let text_size = text.size().y;
            painter.galley(pos2(inner.left(), top), text, theme::TEXT_MUTED);
            top += text_size;
            if let UpdateStatus::Downloading { percent, .. } = status {
                top += GAP;
                let bar =
                    Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), BAR_HEIGHT));
                painter.rect_filled(bar, CornerRadius::same(3), theme::BG_ACTIVE);
                let fill = Rect::from_min_size(
                    bar.min,
                    vec2(bar.width() * f32::from(*percent) / 100.0, BAR_HEIGHT),
                );
                painter.rect_filled(fill, CornerRadius::same(3), theme::BLURPLE);
                top += BAR_HEIGHT;
            }
            let mut clicked = None;
            if let Some((label, enabled)) = action(status) {
                top += GAP;
                let button = Rect::from_min_size(
                    pos2(inner.left(), top),
                    vec2(inner.width(), ACTION_HEIGHT),
                );
                if action_button(ui, button, label, enabled, status) {
                    clicked = Some(PanelClick::Action);
                }
                top += ACTION_HEIGHT;
            }
            top += GAP / 2.0;
            let link =
                Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), HISTORY_HEIGHT));
            if history_link(ui, link) {
                clicked = Some(PanelClick::History);
            }
            clicked
        })
        .inner
}

/// "Histórico de atualizações": quiet until hovered, like a menu item.
fn history_link(ui: &Ui, rect: Rect) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with("update-history"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme::BG_HOVER);
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        HISTORY_LABEL,
        theme::font(13.0, Weight::Semibold),
        color,
    );
    response.clicked()
}

/// The blue (green once ready) button; true when pressed.
fn action_button(ui: &Ui, button: Rect, label: &str, enabled: bool, status: &UpdateStatus) -> bool {
    let painter = ui.painter();
    {
        let response = ui.interact(
            button,
            ui.scope_id().with("update-action"),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let ready = matches!(status, UpdateStatus::Ready { .. });
        let hovered = enabled && response.hovered();
        let fill = match (ready, hovered) {
            (true, true) => READY_HOVER,
            (true, false) => theme::GREEN,
            (false, true) => theme::BLURPLE_HOVER,
            (false, false) => theme::BLURPLE,
        };
        let alpha = if enabled { 1.0 } else { 0.6 };
        painter.rect_filled(button, CornerRadius::same(4), fill.gamma_multiply(alpha));
        painter.text(
            button.center(),
            Align2::CENTER_CENTER,
            label,
            theme::font(13.0, Weight::Semibold),
            Color32::WHITE.gamma_multiply(alpha),
        );
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        enabled && response.clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_where_the_update_stands() {
        let downloading = UpdateStatus::Downloading {
            version: "0.18.0".into(),
            percent: 40,
        };
        assert_eq!(describe(&downloading), "Baixando a versão 0.18.0… 40%");
        assert_eq!(button_label(&downloading), "Baixando atualização (40%)");
        let ready = UpdateStatus::Ready {
            version: "0.18.0".into(),
        };
        assert_eq!(
            button_label(&ready),
            "Atualização pronta: reiniciar e instalar"
        );
        assert_eq!(action(&ready), Some(("Reiniciar e instalar", true)));
        assert_eq!(action(&UpdateStatus::Unsupported), None);
        assert_eq!(
            action(&UpdateStatus::Checking),
            Some(("Procurando…", false))
        );
    }
}
