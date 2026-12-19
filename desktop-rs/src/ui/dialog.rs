//! The modal pieces of desktop.css: the dimmed backdrop under the title bar, the dialog
//! box, its header and footer, its buttons, and the small yes/no dialog (confirmDialog).

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Sense, Shadow, Stroke, Ui, pos2,
    vec2,
};

use super::theme::{self, Weight};

/// `.desk-backdrop`'s padding around the dialog.
pub const BACKDROP_PADDING: f32 = 24.0;
pub const HEAD_PADDING_X: f32 = 20.0;
const FOOT_PADDING: egui::Vec2 = egui::Vec2::new(20.0, 14.0);
pub const BUTTON_HEIGHT: f32 = 38.0;
const BUTTON_PADDING_X: f32 = 18.0;
pub const FOOT_HEIGHT: f32 = BUTTON_HEIGHT + 2.0 * 14.0;
const SMALL_WIDTH: f32 = 440.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Danger,
    Ghost,
}

/// Runs `body` on a layer above everything, over a backdrop that takes every click.
/// Returns what `body` returned and whether the backdrop itself was clicked.
pub fn show_modal<R>(
    ctx: &egui::Context,
    id: &str,
    area: Rect,
    body: impl FnOnce(&mut Ui) -> R,
) -> (R, bool) {
    let layer = egui::Area::new(Id::NULL.with(("janja-modal", id)))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(area);
            let backdrop = ui.interact(area, ui.scope_id().with("backdrop"), Sense::click());
            ui.painter()
                .rect_filled(area, 0.0, Color32::from_black_alpha(178));
            let inner = body(ui);
            (inner, backdrop.clicked())
        });
    layer.inner
}

/// The dialog box: `.desk-modal`'s background, rounding and shadow.
pub fn paint_box(ui: &Ui, rect: Rect) {
    let shadow = Shadow {
        offset: [0, 24],
        blur: 70,
        spread: 0,
        color: Color32::from_black_alpha(153),
    };
    ui.painter()
        .add(shadow.as_shape(rect, CornerRadius::same(10)));
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), theme::BG_MAIN);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, Color32::from_white_alpha(10)),
        egui::StrokeKind::Outside,
    );
}

/// Blocks clicks inside the box from reaching the backdrop.
pub fn claim(ui: &Ui, rect: Rect, salt: &str) {
    ui.interact(rect, ui.scope_id().with(("box", salt)), Sense::click());
}

/// `.desk-modal-head`: the title, then the muted line under it. Returns its height.
pub fn paint_head(ui: &Ui, top_left: Pos2, width: f32, title: &str, sub: &str) -> f32 {
    let text_width = width - 2.0 * HEAD_PADDING_X;
    let title_galley = ui.painter().layout(
        title.to_owned(),
        theme::font(18.0, Weight::Bold),
        theme::TEXT,
        text_width,
    );
    let sub_galley = wrapped(ui, sub, 14.0, theme::TEXT_MUTED, text_width, 20.0);
    let left = top_left.x + HEAD_PADDING_X;
    let title_top = top_left.y + 18.0;
    let sub_top = title_top + title_galley.size().y + 4.0;
    let height = 18.0 + title_galley.size().y + 4.0 + sub_galley.size().y + 12.0;
    ui.painter()
        .galley(pos2(left, title_top), title_galley, theme::TEXT);
    ui.painter()
        .galley(pos2(left, sub_top), sub_galley, theme::TEXT_MUTED);
    height
}

/// Text wrapped at `width` with a fixed line height.
pub fn wrapped(
    ui: &Ui,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
    line_height: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: theme::font(size, Weight::Regular),
            color,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job.wrap.max_width = width.max(1.0);
    ui.painter().layout_job(job)
}

/// The width a footer button takes for `label`.
pub fn button_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font(14.0, Weight::Semibold),
        theme::TEXT,
    );
    galley.size().x + 2.0 * BUTTON_PADDING_X
}

/// `.desk-btn-primary` / `-danger` / `-ghost`; returns whether it was clicked.
pub fn button(ui: &Ui, rect: Rect, label: &str, kind: ButtonKind, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.scope_id().with(("button", label)), sense);
    let hovered = enabled && response.hovered();
    let (fill, text) = match kind {
        ButtonKind::Primary if hovered => (theme::BLURPLE_HOVER, Color32::WHITE),
        ButtonKind::Primary => (theme::BLURPLE, Color32::WHITE),
        ButtonKind::Danger if hovered => (theme::RED_ACTIVE, Color32::WHITE),
        ButtonKind::Danger => (theme::RED, Color32::WHITE),
        ButtonKind::Ghost => (Color32::TRANSPARENT, theme::TEXT),
    };
    let fade = |color: Color32| {
        if enabled {
            color
        } else {
            color.gamma_multiply(0.55)
        }
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), fade(fill));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font(14.0, Weight::Semibold),
        fade(text),
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && response.clicked()
}

/// `.desk-modal-foot`'s background; returns the row the buttons sit in.
pub fn paint_foot(ui: &Ui, rect: Rect) -> Rect {
    let rounding = CornerRadius {
        nw: 0,
        ne: 0,
        sw: 10,
        se: 10,
    };
    ui.painter().rect_filled(rect, rounding, theme::BG_SIDEBAR);
    rect.shrink2(FOOT_PADDING)
}

/// confirmDialog: true for the (red) confirm button, false for the other.
pub fn confirm(
    ctx: &egui::Context,
    area: Rect,
    title: &str,
    text: &str,
    confirm_label: &str,
    cancel_label: &str,
) -> Option<bool> {
    confirm_as(ctx, area, title, text, (confirm_label, ButtonKind::Danger), cancel_label)
}

/// `confirm` with the confirm button's look chosen (Primary for a plain yes).
pub fn confirm_as(
    ctx: &egui::Context,
    area: Rect,
    title: &str,
    text: &str,
    (confirm_label, confirm_kind): (&str, ButtonKind),
    cancel_label: &str,
) -> Option<bool> {
    let (answer, _) = show_modal(ctx, "confirm", area, |ui| {
        let width = SMALL_WIDTH.min(area.width() - 2.0 * BACKDROP_PADDING);
        let text_width = width - 2.0 * HEAD_PADDING_X;
        let title_height = ui
            .painter()
            .layout(
                title.to_owned(),
                theme::font(18.0, Weight::Bold),
                theme::TEXT,
                text_width,
            )
            .size()
            .y;
        let text_height = wrapped(ui, text, 14.0, theme::TEXT_MUTED, text_width, 20.0)
            .size()
            .y;
        let head_height = 18.0 + title_height + 4.0 + text_height + 12.0;
        let rect = Rect::from_center_size(area.center(), vec2(width, head_height + FOOT_HEIGHT));
        paint_box(ui, rect);
        claim(ui, rect, "confirm");
        paint_head(ui, rect.min, width, title, text);
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - FOOT_HEIGHT), rect.max);
        let row = paint_foot(ui, foot);
        let confirm_width = button_width(ui, confirm_label);
        let confirm_rect = Rect::from_min_size(
            pos2(row.right() - confirm_width, row.top()),
            vec2(confirm_width, BUTTON_HEIGHT),
        );
        let cancel_width = button_width(ui, cancel_label);
        let cancel_rect = Rect::from_min_size(
            pos2(confirm_rect.left() - 10.0 - cancel_width, row.top()),
            vec2(cancel_width, BUTTON_HEIGHT),
        );
        if button(ui, confirm_rect, confirm_label, confirm_kind, true) {
            Some(true)
        } else if button(ui, cancel_rect, cancel_label, ButtonKind::Ghost, true) {
            Some(false)
        } else {
            None
        }
    });
    answer
}
