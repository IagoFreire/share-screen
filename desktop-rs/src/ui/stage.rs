//! The player on the stage (watchView.ts's markup with ui/app.css): the picture
//! letterboxed on black, the idle screen, "Carregando a live…", and the control bar that
//! rises from the bottom while the pointer is near it.

use std::f32::consts::TAU;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, epaint, pos2,
    vec2,
};

use super::player_menus::{self, Anchors, Menu};
use super::theme::{self, Weight};
use super::video_paint;
use super::widgets::{Icon, paint_icon, paint_paragraph, paint_text};
use crate::player::Player;
use crate::player::audio::MAX_VOLUME;
use crate::player::watch::Idle;

/// `--player-text`, `--player-tile`, `--player-off` (premultiplied).
pub(super) const PLAYER_TEXT: Color32 = Color32::from_rgb(0xdb, 0xde, 0xe1);
pub(super) const TILE: Color32 = Color32::from_rgba_premultiplied(18, 19, 20, 153);
const TILE_HOVER: Color32 = Color32::from_rgba_premultiplied(45, 47, 51, 217);
const OFF: Color32 = Color32::from_rgba_premultiplied(63, 16, 17, 66);
pub(super) const PRESSED: Color32 = Color32::from_rgb(0x38, 0x3a, 0x40);
/// `.icon-btn.is-active`: rgba(88, 101, 242, .3) and #c9cdfb.
const ACTIVE: Color32 = Color32::from_rgba_premultiplied(26, 30, 73, 77);
const ACTIVE_TEXT: Color32 = Color32::from_rgb(0xc9, 0xcd, 0xfb);
const IDLE_ICON: Color32 = Color32::from_rgb(0x4e, 0x50, 0x58);

pub(super) const BUTTON: egui::Vec2 = egui::Vec2::new(34.0, 32.0);
pub(super) const GAP: f32 = 4.0;
const SLIDER_WIDTH: f32 = 88.0;

pub enum StageAction {
    ToggleFullscreen,
    /// Into a small window of its own, always on top.
    PopOut,
    /// Stop watching this live (an extra one leaves the grid).
    Close,
}

/// How one live sits on the stage.
#[derive(Clone, Copy)]
pub struct TileLook<'a> {
    pub fullscreen: bool,
    /// One of several lives on screen: its presenter's name shows, and it can be closed.
    pub in_grid: bool,
    pub name: Option<&'a str>,
    /// The keyboard shortcuts go to one live only.
    pub shortcuts: bool,
}

pub fn show(
    ui: &mut Ui,
    rect: Rect,
    player: &mut Player,
    look: TileLook<'_>,
) -> Option<StageAction> {
    let fullscreen = look.fullscreen;
    let radius = if fullscreen && !look.in_grid { 0 } else { 8 };
    if !fullscreen {
        let shadow = epaint::Shadow {
            offset: [0, 12],
            blur: 36,
            spread: 0,
            color: Color32::from_black_alpha(89),
        };
        ui.painter()
            .add(shadow.as_shape(rect, CornerRadius::same(radius)));
    }
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), Color32::BLACK);

    if let Some(picture) = player.picture() {
        let size = vec2(picture.width as f32, picture.height as f32);
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let shown = Rect::from_center_size(rect.center(), size * scale);
        video_paint::paint(ui.painter(), shown, player.key(), picture.upload);
        if !look.in_grid || look.fullscreen {
            remote_capture(ui, shown, player);
        }
    }

    if look.shortcuts && player_menus::stats_shortcut(ui) {
        player.toggle_stats();
    }
    if player.loading() {
        loading(ui, rect);
    }
    if let Some(idle) = player.watch.idle() {
        idle_screen(ui, rect, radius, &idle);
        if let Some(button) = idle.button
            && idle_button(ui, rect, idle.subtitle, button.label())
        {
            player.press_idle_button(button);
        }
    }
    player_menus::stats_panel(ui, rect, player);
    let mut action = controls(ui, rect, player, fullscreen);
    if look.in_grid {
        if let Some(name) = look.name {
            name_tag(ui, rect, name);
        }
        if close_button(ui, rect) {
            action = Some(StageAction::Close);
        }
    }
    action
}

/// Who is live in this tile, in its top-left corner.
/// While this viewer controls the presenter's PC: the mouse over the picture and, once
/// they clicked into it, the keyboard go there. Also the short notice when it ends.
fn remote_capture(ui: &mut Ui, shown: Rect, player: &mut Player) {
    use crate::player::remote::RemoteStatus;
    use crate::remote::RemoteInputEvent;
    use crate::remote::capture::{modifiers_event, translate};

    let now = std::time::Instant::now();
    let hint = |ui: &Ui, text: &str| {
        let font = theme::font(13.0, theme::Weight::Semibold);
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, theme::TEXT);
        let pill = Rect::from_center_size(
            pos2(shown.center().x, shown.top() + 22.0),
            galley.size() + vec2(20.0, 10.0),
        );
        ui.painter().rect_filled(pill, CornerRadius::same(8), Color32::from_black_alpha(170));
        ui.painter().galley(pill.min + vec2(10.0, 5.0), galley, theme::TEXT);
    };
    if let Some(notice) = player.remote.notice(now) {
        hint(ui, notice);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    if player.remote.status != RemoteStatus::Active {
        return;
    }
    let events = ui.input(|input| input.events.clone());
    let had_focus = player.remote.keyboard_focus;
    for event in &events {
        if let egui::Event::PointerButton { pos, pressed: true, .. } = event {
            player.remote.keyboard_focus = shown.contains(*pos);
        }
    }
    if had_focus && !player.remote.keyboard_focus {
        player.send_remote(&modifiers_event(egui::Modifiers::NONE));
    }
    let hovered = ui.rect_contains_pointer(shown);
    let focus = player.remote.keyboard_focus;
    for event in &events {
        if matches!(event, egui::Event::MouseWheel { .. }) && !hovered {
            continue;
        }
        for remote in translate(event, shown, focus) {
            let remote = match remote {
                RemoteInputEvent::Move { .. } => player.remote.throttle.offer(remote, now),
                other => Some(other),
            };
            if let Some(remote) = remote {
                player.send_remote(&remote);
            }
        }
    }
    if let Some(remote) = player.remote.throttle.flush(now) {
        player.send_remote(&remote);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    hint(
        ui,
        if focus {
            "Controlando · clique fora do vídeo para soltar o teclado"
        } else {
            "Clique no vídeo para controlar · clique fora para soltar o teclado"
        },
    );
}

fn name_tag(ui: &Ui, rect: Rect, name: &str) {
    let font = theme::font(13.0, Weight::Semibold);
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, PLAYER_TEXT);
    let width = (galley.size().x + 16.0).min(rect.width() - 60.0);
    if width <= 16.0 {
        return;
    }
    let tag = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(width, 24.0));
    ui.painter().rect_filled(tag, CornerRadius::same(6), TILE);
    paint_text(
        ui,
        pos2(tag.left() + 8.0, tag.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::font(13.0, Weight::Semibold),
        PLAYER_TEXT,
        width - 16.0,
    );
}

/// "Fechar esta live", top-right, while the pointer is over the tile.
fn close_button(ui: &mut Ui, rect: Rect) -> bool {
    let over = ui
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|pos| rect.contains(pos));
    if !over {
        return false;
    }
    let button = Rect::from_min_size(
        pos2(rect.right() - 10.0 - BUTTON.x, rect.top() + 10.0),
        BUTTON,
    );
    icon_button(
        ui,
        button,
        "close-live",
        Icon::Close,
        "Fechar esta live",
        ButtonLook::Plain,
    )
}

/// Where a live playing in picture-in-picture would be: it says so, and brings it back.
pub fn popped_out(ui: &mut Ui, rect: Rect, fullscreen: bool) -> bool {
    let idle = Idle {
        title: "Tocando em picture-in-picture",
        subtitle: "A live está numa janelinha à parte, sempre no topo.",
        button: None,
    };
    let radius = if fullscreen { 0 } else { 8 };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), Color32::BLACK);
    idle_screen(ui, rect, radius, &idle);
    idle_button(ui, rect, idle.subtitle, "Trazer de volta")
}

// --- "Carregando a live…" ---

fn loading(ui: &Ui, rect: Rect) {
    let center = rect.center() - vec2(0.0, 14.0);
    let painter = ui.painter();
    painter.circle_stroke(
        center,
        16.5,
        Stroke::new(3.0, Color32::from_rgba_unmultiplied(219, 222, 225, 46)),
    );
    let turn = (ui.input(|input| input.time) / 0.9).fract() as f32 * TAU;
    let points: Vec<Pos2> = (0..=16)
        .map(|step| {
            let angle = turn + step as f32 / 16.0 * TAU / 4.0;
            center + 16.5 * vec2(angle.cos(), angle.sin())
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(3.0, theme::BLURPLE)));
    painter.text(
        pos2(center.x, center.y + 18.0 + 12.0),
        Align2::CENTER_TOP,
        "Carregando a live…",
        theme::font(15.0, Weight::Regular),
        PLAYER_TEXT,
    );
    ui.ctx().request_repaint();
}

// --- Idle screen ---

/// `radial-gradient(circle at 50% 40%, #2b2d31 0%, #1a1b1e 70%)`, as a fan of triangles.
fn radial_background(ui: &Ui, rect: Rect, radius: u8) {
    const INNER: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
    const OUTER: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x1e);
    const STEPS: u32 = 64;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), OUTER);
    let center = pos2(rect.center().x, rect.top() + rect.height() * 0.4);
    let reach = [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ]
    .iter()
    .map(|corner| corner.distance(center))
    .fold(0.0, f32::max)
        * 0.7;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, INNER);
    for step in 0..=STEPS {
        let angle = step as f32 / STEPS as f32 * TAU;
        mesh.colored_vertex(center + reach * vec2(angle.cos(), angle.sin()), OUTER);
        if step > 0 {
            mesh.add_triangle(0, step, step + 1);
        }
    }
    ui.painter().with_clip_rect(rect.shrink(1.0)).add(mesh);
}

const IDLE_TITLE_SIZE: f32 = 16.8;
const IDLE_TEXT_SIZE: f32 = 13.6;
/// `max-width: 32ch`.
const IDLE_TEXT_WIDTH: f32 = 250.0;
const IDLE_BUTTON_HEIGHT: f32 = 30.0;

struct IdleLayout {
    icon: Rect,
    title_top: f32,
    text_top: f32,
    button_top: f32,
}

fn idle_layout(ui: &Ui, rect: Rect, subtitle: &str, with_button: bool) -> IdleLayout {
    let text_width = IDLE_TEXT_WIDTH.min(rect.width() - 48.0);
    let lines = ui
        .painter()
        .layout(
            subtitle.to_owned(),
            theme::font(IDLE_TEXT_SIZE, Weight::Regular),
            Color32::WHITE,
            text_width,
        )
        .rows
        .len()
        .max(1);
    let text_height = lines as f32 * IDLE_TEXT_SIZE * 1.4;
    let title_height = IDLE_TITLE_SIZE * 1.4;
    let button = if with_button {
        11.0 + IDLE_BUTTON_HEIGHT
    } else {
        0.0
    };
    let total = 46.0 + 6.4 + 6.4 + title_height + 6.4 + text_height + button;
    let top = rect.center().y - total / 2.0;
    let icon = Rect::from_center_size(pos2(rect.center().x, top + 23.0), vec2(46.0, 46.0));
    let title_top = icon.bottom() + 12.8;
    let text_top = title_top + title_height + 6.4;
    IdleLayout {
        icon,
        title_top,
        text_top,
        button_top: text_top + text_height + 11.0,
    }
}

fn idle_screen(ui: &Ui, rect: Rect, radius: u8, idle: &Idle) {
    let (title, subtitle) = (idle.title, idle.subtitle);
    radial_background(ui, rect, radius);
    let layout = idle_layout(ui, rect, subtitle, idle.button.is_some());
    paint_icon(ui, Icon::Idle, layout.icon, IDLE_ICON);
    paint_text(
        ui,
        pos2(rect.center().x, layout.title_top),
        Align2::CENTER_TOP,
        title,
        theme::font(IDLE_TITLE_SIZE, Weight::Semibold),
        theme::TEXT,
        rect.width() - 48.0,
    );
    paint_paragraph(
        ui,
        pos2(rect.center().x, layout.text_top),
        subtitle,
        theme::font(IDLE_TEXT_SIZE, Weight::Regular),
        theme::TEXT_MUTED,
        IDLE_TEXT_WIDTH.min(rect.width() - 48.0),
        IDLE_TEXT_SIZE * 1.4,
    );
}

/// "Retomar aqui" / "Voltar a assistir": a plain Discord button under the text.
fn idle_button(ui: &mut Ui, rect: Rect, subtitle: &str, label: &str) -> bool {
    let layout = idle_layout(ui, rect, subtitle, true);
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font(13.0, Weight::Semibold),
        Color32::WHITE,
    );
    let size = vec2(galley.size().x + 24.0, IDLE_BUTTON_HEIGHT);
    let button = Rect::from_min_size(
        pos2(rect.center().x - size.x / 2.0, layout.button_top),
        size,
    );
    let response = ui
        .interact(button, ui.scope_id().with("idle-button"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if response.hovered() {
        theme::BLURPLE_HOVER
    } else {
        theme::BLURPLE
    };
    let pressed = if response.is_pointer_button_down_on() {
        1.0
    } else {
        0.0
    };
    let button = button.translate(vec2(0.0, pressed));
    ui.painter()
        .rect_filled(button, CornerRadius::same(4), fill);
    ui.painter().galley(
        button.center() - galley.size() / 2.0,
        galley,
        Color32::WHITE,
    );
    response.clicked()
}

// --- Control bar ---

/// The bar shows while the pointer is in the bottom strip (`.controls-zone`).
fn controls(ui: &mut Ui, rect: Rect, player: &mut Player, fullscreen: bool) -> Option<StageAction> {
    let zone_height = (rect.height() * 0.28).max(90.0).min(rect.height());
    let zone = Rect::from_min_max(pos2(rect.left(), rect.bottom() - zone_height), rect.max);
    // A panel open keeps the bar up, or reaching for its far edge would fade both.
    let hovering = ui
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|pos| zone.contains(pos))
        || player_menus::open_menu(ui.ctx(), player.key()) != Menu::None;
    let shown = ui
        .ctx()
        .animate_bool_with_time(ui.scope_id().with("controls"), hovering, 0.18);
    if shown <= 0.0 {
        return None;
    }
    let drop = (1.0 - shown) * 9.6;
    let bar = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - 58.0 + drop),
        pos2(rect.right(), rect.bottom() + drop),
    );
    bar_background(ui, bar, rect, shown);
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    bar_ui.set_opacity(shown);
    let ui = &mut bar_ui;
    let row_center = bar.bottom() - 12.0 - BUTTON.y / 2.0;
    let mut right = bar.right() - 12.0;
    let mut action = None;

    let (icon, tip) = if fullscreen {
        (Icon::FullscreenExit, "Sair da tela cheia")
    } else {
        (Icon::FullscreenEnter, "Tela cheia")
    };
    let mut row = Row {
        right: &mut right,
        center_y: row_center,
    };
    if row.button(ui, "fullscreen", icon, tip, ButtonLook::Plain) {
        action = Some(StageAction::ToggleFullscreen);
    }
    let look = if player.watch.is_watching() && !player.watch.video_disabled {
        ButtonLook::Plain
    } else {
        ButtonLook::Disabled
    };
    let tip = "Picture-in-picture: janelinha sempre no topo";
    if row.button(ui, "pip", Icon::PictureInPicture, tip, look) {
        action = Some(StageAction::PopOut);
    }
    volume_group(ui, &mut row, player);
    let mut anchors = Anchors::default();

    let video_off = player.watch.video_disabled;
    let video_available = !player.watch.paused_here && player.watch.is_watching();
    let look = match (video_available, video_off) {
        (false, _) => ButtonLook::Disabled,
        (true, true) => ButtonLook::Off,
        (true, false) => ButtonLook::Plain,
    };
    let (icon, tip) = if video_off {
        (Icon::VideoOff, "Ativar vídeo")
    } else {
        (Icon::Video, "Desativar vídeo (somente áudio)")
    };
    if row.button(ui, "video", icon, tip, look) {
        player.toggle_video();
    }
    player_menus::admin_buttons(ui, &mut row, player, &mut anchors);
    if player.shows_live_button() {
        let look = if player.can_jump_to_live() {
            ButtonLook::Plain
        } else {
            ButtonLook::Disabled
        };
        let tip = "Atualizar: voltar ao ao vivo";
        if row.button(ui, "live", Icon::Refresh, tip, look) {
            player.jump_to_live();
        }
    }
    player_menus::text_buttons(ui, &mut row, player, &mut anchors);

    let status_left = bar.left() + 16.0 + 4.0;
    let max_width = *row.right - 8.0 - status_left - GAP - BUTTON.x;
    let status = player.watch.status_text();
    let font = theme::font(13.0, Weight::Regular);
    let mut status_right = status_left;
    for (offset, color) in [(1.0, Color32::from_black_alpha(153)), (0.0, PLAYER_TEXT)] {
        let shown = paint_text(
            ui,
            pos2(status_left, row_center + offset),
            Align2::LEFT_CENTER,
            &status,
            font.clone(),
            color,
            max_width,
        );
        status_right = shown.right();
    }
    player_menus::viewers_button(ui, status_right + GAP, row_center, player, &mut anchors);
    player_menus::show_open_menu(ui, player, &anchors);
    action
}

/// The dark gradient rising behind the bar.
fn bar_background(ui: &Ui, bar: Rect, clip: Rect, shown: f32) {
    let alpha = |a: f32| Color32::from_black_alpha((a * shown * 255.0) as u8);
    let stops = [(0.0, alpha(0.82)), (0.45, alpha(0.6)), (1.0, alpha(0.0))];
    let mut mesh = Mesh::default();
    for (index, (at, color)) in stops.iter().enumerate() {
        let y = bar.bottom() - bar.height() * at;
        mesh.colored_vertex(pos2(bar.left(), y), *color);
        mesh.colored_vertex(pos2(bar.right(), y), *color);
        if index > 0 {
            let base = (index as u32 - 1) * 2;
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base + 1, base + 2, base + 3);
        }
    }
    ui.painter().with_clip_rect(clip).add(mesh);
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ButtonLook {
    Plain,
    /// `.is-danger`: ending someone's live, red until hovered.
    Danger,
    /// `.is-active`: its list is open.
    Active,
    /// `.is-off`: switched off, in the muted-mic red.
    Off,
    Disabled,
    /// Inside the volume tile, which draws the background.
    Bare,
    BareOff,
    BareDisabled,
}

/// Buttons placed right to left along the bar.
pub(super) struct Row<'a> {
    pub(super) right: &'a mut f32,
    pub(super) center_y: f32,
}

impl Row<'_> {
    pub(super) fn take(&mut self, width: f32) -> Rect {
        let rect = Rect::from_min_size(
            pos2(*self.right - width, self.center_y - BUTTON.y / 2.0),
            vec2(width, BUTTON.y),
        );
        *self.right = rect.left() - GAP;
        rect
    }

    pub(super) fn button(
        &mut self,
        ui: &mut Ui,
        id: &str,
        icon: Icon,
        tip: &str,
        look: ButtonLook,
    ) -> bool {
        self.button_rect(ui, id, icon, tip, look).1
    }

    /// Like `button`, also saying where it went (a panel hangs from it).
    pub(super) fn button_rect(
        &mut self,
        ui: &mut Ui,
        id: &str,
        icon: Icon,
        tip: &str,
        look: ButtonLook,
    ) -> (Rect, bool) {
        let rect = self.take(BUTTON.x);
        (rect, icon_button(ui, rect, id, icon, tip, look))
    }
}

/// One `.icon-btn`. Returns whether it was clicked.
pub(super) fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    icon: Icon,
    tip: &str,
    look: ButtonLook,
) -> bool {
    let disabled = matches!(look, ButtonLook::Disabled | ButtonLook::BareDisabled);
    let bare = matches!(
        look,
        ButtonLook::Bare | ButtonLook::BareOff | ButtonLook::BareDisabled
    );
    let off = matches!(look, ButtonLook::Off | ButtonLook::BareOff);
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("player-button", id)),
            Sense::click(),
        )
        .on_hover_text(tip);
    let hovered = response.hovered() && !disabled;
    let pressed = response.is_pointer_button_down_on() && !disabled;
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let danger = look == ButtonLook::Danger;
    let active = look == ButtonLook::Active;
    let fill = if bare {
        Color32::TRANSPARENT
    } else if active {
        ACTIVE
    } else if danger && hovered {
        theme::RED
    } else if pressed {
        PRESSED
    } else if hovered {
        theme::BG_ACTIVE
    } else if off {
        OFF
    } else {
        TILE
    };
    let color = if active {
        ACTIVE_TEXT
    } else if danger && hovered {
        Color32::WHITE
    } else if off || danger {
        theme::RED
    } else if hovered {
        theme::TEXT
    } else {
        PLAYER_TEXT
    };
    let color = if disabled {
        color.gamma_multiply(0.45)
    } else {
        color
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    paint_icon(
        ui,
        icon,
        Rect::from_center_size(rect.center(), vec2(19.0, 19.0)),
        color,
    );
    response.clicked() && !disabled
}

/// Mute button and slider sharing one tile (`.volume-group`).
fn volume_group(ui: &mut Ui, row: &mut Row<'_>, player: &mut Player) {
    let tile = row.take(BUTTON.x + GAP + SLIDER_WIDTH + 12.0);
    let disabled = player.sound_disabled();
    let muted = player.volume() == 0.0;
    let hovered = ui
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|pos| tile.contains(pos));
    let fill = if muted && !disabled {
        OFF
    } else if hovered {
        TILE_HOVER
    } else {
        TILE
    };
    ui.painter().rect_filled(tile, CornerRadius::same(8), fill);

    let mute = Rect::from_min_size(tile.min, BUTTON);
    let (icon, look) = match (disabled, muted) {
        (true, _) => (Icon::Muted, ButtonLook::BareDisabled),
        (false, true) => (Icon::Muted, ButtonLook::BareOff),
        (false, false) => (Icon::Volume, ButtonLook::Bare),
    };
    if icon_button(ui, mute, "mute", icon, "Mudo", look) {
        player.toggle_mute();
    }
    volume_slider(ui, mute.right() + GAP, tile.center().y, player, disabled);
}

fn volume_slider(ui: &mut Ui, left: f32, center_y: f32, player: &mut Player, disabled: bool) {
    let track = Rect::from_min_size(pos2(left, center_y - 2.0), vec2(SLIDER_WIDTH, 4.0));
    let percent = (player.volume() * 100.0).round();
    let response = ui
        .interact(
            track.expand2(vec2(6.0, 10.0)),
            ui.scope_id().with("volume-slider"),
            Sense::click_and_drag(),
        )
        .on_hover_text(format!("Volume: {percent}%"));
    if !disabled
        && (response.dragged() || response.clicked())
        && let Some(pos) = response.interact_pointer_pos()
    {
        let fraction = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        player.set_volume(fraction * MAX_VOLUME);
    }
    let dim = |color: Color32| {
        if disabled {
            color.gamma_multiply(0.4)
        } else {
            color
        }
    };
    let fill_x = track.left() + track.width() * player.volume() / MAX_VOLUME;
    ui.painter().rect_filled(
        track,
        CornerRadius::same(2),
        dim(Color32::from_white_alpha(41)),
    );
    ui.painter().rect_filled(
        Rect::from_min_max(track.min, pos2(fill_x, track.bottom())),
        CornerRadius::same(2),
        dim(theme::BLURPLE),
    );
    let thumb = pos2(fill_x, track.center().y);
    let radius = if response.hovered() && !disabled {
        7.2
    } else {
        6.0
    };
    ui.painter().circle_filled(
        thumb + vec2(0.0, 1.0),
        radius + 1.0,
        dim(Color32::from_black_alpha(60)),
    );
    ui.painter()
        .circle_filled(thumb, radius, dim(Color32::WHITE));
}
