//! The small menu your own picture opens in the user panel: who is logged in and
//! "Sair da conta". It sits above the picture, inside the window.

use eframe::egui::{self, Align2, CornerRadius, Id, Order, Rect, Sense, pos2, vec2};

use super::theme::{self, Weight};
use super::voice_panel::paint_card;
use super::widgets::{Icon, paint_avatar, paint_icon, paint_text};
use crate::auth::User;

const WIDTH: f32 = 224.0;
const PADDING: f32 = 8.0;
const HEAD_HEIGHT: f32 = 40.0;
const ITEM_HEIGHT: f32 = 32.0;
/// Between the picture and the menu, and between the menu and the window's edges.
const GAP: f32 = 8.0;
const HEIGHT: f32 = PADDING + HEAD_HEIGHT + PADDING + 1.0 + PADDING + ITEM_HEIGHT + PADDING;
const LOGOUT: &str = "Sair da conta";

fn open_id() -> Id {
    Id::NULL.with("account-menu-open")
}

pub fn toggle(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        let open = data.get_temp::<bool>(open_id()).unwrap_or(false);
        data.insert_temp(open_id(), !open);
    });
}

fn set_open(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|data| data.insert_temp(open_id(), open));
}

fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(open_id()).unwrap_or(false))
}

/// Above `anchor`, its left edge lined up with it, kept inside `screen`.
fn menu_rect(anchor: Rect, screen: Rect) -> Rect {
    let left = anchor
        .left()
        .min(screen.right() - WIDTH - GAP)
        .max(screen.left() + GAP);
    let top = (anchor.top() - GAP - HEIGHT)
        .max(screen.top() + GAP)
        .min(screen.bottom() - HEIGHT - GAP);
    Rect::from_min_size(pos2(left, top), vec2(WIDTH, HEIGHT))
}

/// Draws the menu when it is open, above `anchor` (the picture). True when "Sair da
/// conta" was clicked; the menu closes then, on a click outside it, and on Esc.
pub fn show(ctx: &egui::Context, anchor: Rect, user: &User) -> bool {
    if !is_open(ctx) {
        return false;
    }
    let screen = ctx.content_rect();
    let rect = menu_rect(anchor, screen);
    let clicked = egui::Area::new(Id::NULL.with("account-menu"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            paint_card(ui, rect);
            ui.interact(rect, ui.scope_id().with("block"), Sense::click());
            let inner = rect.shrink(PADDING);
            paint_head(
                ui,
                Rect::from_min_size(inner.min, vec2(inner.width(), HEAD_HEIGHT)),
                user,
            );
            let line_y = inner.top() + HEAD_HEIGHT + PADDING;
            ui.painter().hline(
                inner.x_range(),
                line_y + 0.5,
                egui::Stroke::new(1.0, theme::BG_ACTIVE),
            );
            let item = Rect::from_min_size(
                pos2(inner.left(), line_y + 1.0 + PADDING),
                vec2(inner.width(), ITEM_HEIGHT),
            );
            logout_item(ui, item)
        })
        .inner;
    let pressed_outside = ctx.input(|input| {
        input.pointer.any_pressed()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|pos| !rect.contains(pos) && !anchor.contains(pos))
    });
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if clicked || pressed_outside || escape {
        set_open(ctx, false);
    }
    clicked
}

/// Your picture and name, like the panel shows them.
fn paint_head(ui: &egui::Ui, rect: Rect, user: &User) {
    let name = user.display_name();
    let avatar = Rect::from_min_size(
        pos2(rect.left() + 4.0, rect.center().y - 16.0),
        vec2(32.0, 32.0),
    );
    paint_avatar(ui, avatar, name, user.avatar_url.as_deref(), &user.id);
    paint_text(
        ui,
        pos2(avatar.right() + 10.0, avatar.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::font(15.0, Weight::Bold),
        theme::TEXT,
        rect.right() - avatar.right() - 14.0,
    );
}

/// Red, like Discord's "Sair": it fills red on hover. Returns whether it was clicked.
fn logout_item(ui: &mut egui::Ui, rect: Rect) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with("logout"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme::RED);
        egui::Color32::WHITE
    } else {
        theme::ERROR
    };
    paint_text(
        ui,
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        LOGOUT,
        theme::font(14.0, Weight::Semibold),
        color,
        rect.width() - 44.0,
    );
    paint_icon(
        ui,
        Icon::Logout,
        Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(18.0, 18.0)),
        color,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0))
    }

    #[test]
    fn opens_above_the_picture_lined_up_with_it() {
        let picture = Rect::from_min_size(pos2(80.0, 740.0), vec2(32.0, 32.0));
        let menu = menu_rect(picture, screen());
        assert_eq!(menu.left(), 80.0);
        assert_eq!(menu.bottom(), picture.top() - GAP);
        assert_eq!(menu.width(), WIDTH);
    }

    #[test]
    fn stays_inside_the_window() {
        let near_the_top = Rect::from_min_size(pos2(1190.0, 10.0), vec2(32.0, 32.0));
        let menu = menu_rect(near_the_top, screen());
        assert!(screen().contains_rect(menu));
        assert_eq!(menu.top(), GAP);
        assert_eq!(menu.right(), screen().right() - GAP);
    }
}
