//! The frameless window's own chrome (`titleBar` in shell.ts): the Janja mark and name,
//! dragging, double-click to maximize, the three window buttons, and resizing from the
//! edges that a frameless window no longer gets from Windows.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Image, Rect, ResizeDirection, Sense, Ui, ViewportCommand,
    pos2, vec2,
};

use super::theme::{self, Weight};
use super::widgets::{Icon, paint_icon};

const APP_NAME: &str = "Janja";
const WINDOW_BUTTON_WIDTH: f32 = 46.0;
const WINDOW_ICON_SIZE: f32 = 10.0;
const MARK_SIZE: f32 = 18.0;
/// How close to the window's edge the pointer resizes instead of clicking.
const RESIZE_BORDER: f32 = 5.0;

pub const JANJA_PNG: &[u8] = include_bytes!("../../assets/janja.png");
pub const JANJA_URI: &str = "bytes://janja.png";

pub fn janja_image() -> Image<'static> {
    Image::from_bytes(JANJA_URI, JANJA_PNG)
}

fn is_maximized(ui: &Ui) -> bool {
    ui.ctx()
        .input(|input| input.viewport().maximized)
        .unwrap_or(false)
}

/// Draws the 32px bar across the top of `rect`.
pub fn title_bar(ui: &mut Ui, rect: Rect) {
    ui.painter().rect_filled(rect, 0.0, theme::BG_DEEP);

    let drag = ui.interact(
        rect,
        ui.scope_id().with("titlebar"),
        Sense::click_and_drag(),
    );
    if drag.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!is_maximized(ui)));
    } else if drag.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }

    let mark = Rect::from_center_size(
        pos2(rect.left() + 12.0 + MARK_SIZE / 2.0, rect.center().y),
        vec2(MARK_SIZE, MARK_SIZE),
    );
    janja_image()
        .corner_radius(5)
        .fit_to_exact_size(mark.size())
        .paint_at(ui, mark);
    ui.painter().text(
        pos2(mark.right() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        APP_NAME,
        theme::font(12.0, Weight::Bold),
        theme::TEXT_DIM,
    );

    let buttons = [
        ("Minimizar", Icon::Minimize, false),
        ("Maximizar", Icon::Maximize, false),
        ("Fechar", Icon::Close, true),
    ];
    for (index, (label, icon, is_close)) in buttons.into_iter().enumerate() {
        let right = rect.right() - WINDOW_BUTTON_WIDTH * (2 - index) as f32;
        let button = Rect::from_min_max(
            pos2(right - WINDOW_BUTTON_WIDTH, rect.top()),
            pos2(right, rect.bottom()),
        );
        let response = ui
            .interact(button, ui.scope_id().with(label), Sense::click())
            .on_hover_text(label);
        let (fill, color) = match (response.hovered(), is_close) {
            (true, true) => (theme::CLOSE_RED, Color32::WHITE),
            (true, false) => (Color32::from_white_alpha(20), theme::TEXT),
            (false, _) => (Color32::TRANSPARENT, theme::TEXT_DIM),
        };
        ui.painter().rect_filled(button, 0.0, fill);
        let glyph =
            Rect::from_center_size(button.center(), vec2(WINDOW_ICON_SIZE, WINDOW_ICON_SIZE));
        paint_icon(ui, icon, glyph, color);
        if response.clicked() {
            let command = match icon {
                Icon::Minimize => ViewportCommand::Minimized(true),
                Icon::Maximize => ViewportCommand::Maximized(!is_maximized(ui)),
                _ => ViewportCommand::Close,
            };
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

pub(super) fn edge_at(window: Rect, pointer: egui::Pos2, border: f32) -> Option<ResizeDirection> {
    let west = pointer.x - window.left() < border;
    let east = window.right() - pointer.x < border;
    let north = pointer.y - window.top() < border;
    let south = window.bottom() - pointer.y < border;
    match (north, south, west, east) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::NorthEast),
        (_, true, true, _) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, ..) => Some(ResizeDirection::North),
        (_, true, ..) => Some(ResizeDirection::South),
        (_, _, true, _) => Some(ResizeDirection::West),
        (_, _, _, true) => Some(ResizeDirection::East),
        _ => None,
    }
}

fn cursor_for(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}

/// Lets the window be resized from its edges; nothing while maximized.
pub fn resize_edges(ui: &Ui, window: Rect) {
    resize_edges_within(ui, window, RESIZE_BORDER);
}

/// Same, with a border `border` points wide (the picture-in-picture's is wider).
pub fn resize_edges_within(ui: &Ui, window: Rect, border: f32) {
    if is_maximized(ui) {
        return;
    }
    let (pointer, pressed) = ui
        .ctx()
        .input(|input| (input.pointer.hover_pos(), input.pointer.primary_pressed()));
    let Some(direction) = pointer.and_then(|pointer| edge_at(window, pointer, border)) else {
        return;
    };
    ui.ctx().set_cursor_icon(cursor_for(direction));
    if pressed {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_edge_under_the_pointer() {
        let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        assert_eq!(edge_at(window, pos2(400.0, 300.0), RESIZE_BORDER), None);
        assert_eq!(
            edge_at(window, pos2(1.0, 1.0), RESIZE_BORDER),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            edge_at(window, pos2(799.0, 300.0), RESIZE_BORDER),
            Some(ResizeDirection::East)
        );
        assert_eq!(
            edge_at(window, pos2(400.0, 598.0), RESIZE_BORDER),
            Some(ResizeDirection::South)
        );
    }
}
