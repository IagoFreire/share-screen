//! The player bar's extra buttons and the little panels they open, drawn like the
//! current app's (ui/app.css): "Na sala" beside the status, and to the left of
//! "Atualizar" the quality picker, "Ganho", "Sons" and "Apps"; for admins also "assistir
//! oculto", the alert bell and "Encerrar". Plus "Estatísticas" (Ctrl+Shift+S).

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Galley, Id, Order, Pos2, Rect, Sense, Stroke, Ui, Vec2,
    epaint, pos2, vec2,
};

use super::stage::{BUTTON, ButtonLook, PLAYER_TEXT, Row, TILE};
use super::theme::{self, Weight};
use super::widgets::{Icon, color_for, paint_text};
use crate::player::Player;
use crate::player::remote::ControlChoice;
use crate::player::admin::{
    self, ALERT_ITEMS, AppAudioRow, GAIN_PRESETS, GAIN_STEP_PERCENT, MAX_GAIN_PERCENT,
    QualityChoice,
};
use crate::player::muted::{self, MutedAppRow};

/// `.gain-pop` and friends: #1e1f22 with a faint ring.
const POP: Color32 = Color32::from_rgb(0x1e, 0x1f, 0x22);
const POP_TEXT: Color32 = Color32::from_rgb(0xdb, 0xde, 0xe1);
const HINT: Color32 = Color32::from_rgb(0x94, 0x9b, 0xa4);
const ROW: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
const BOOSTED: Color32 = Color32::from_rgb(0xf0, 0xb2, 0x32);
const GREEN_ACTIVE: Color32 = Color32::from_rgb(0x24, 0x80, 0x46);
/// `avatarColor(null)`: the last of the avatar colors.
const NO_ID_AVATAR: Color32 = Color32::from_rgb(0x74, 0x7f, 0x8d);
/// `bottom: calc(100% + 12px)`.
const POP_GAP: f32 = 12.0;

/// Which panel is open; only one at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Menu {
    #[default]
    None,
    Alert,
    Gain,
    Sounds,
    Apps,
    Quality,
    Viewers,
}

fn menu_id() -> Id {
    Id::NULL.with("janja-player-menu")
}

/// The panel open on player `key`'s bar; with several lives on screen, one of them has
/// it at most.
pub fn open_menu(ctx: &egui::Context, key: u64) -> Menu {
    ctx.data(|data| data.get_temp::<(u64, Menu)>(menu_id()))
        .filter(|(owner, _)| *owner == key)
        .map_or(Menu::None, |(_, menu)| menu)
}

fn set_menu(ctx: &egui::Context, player: &mut Player, menu: Menu) {
    let before = open_menu(ctx, player.key());
    if before == menu {
        return;
    }
    if before == Menu::Viewers {
        player.close_viewers();
    }
    if menu == Menu::Viewers {
        player.open_viewers();
    }
    let key = player.key();
    ctx.data_mut(|data| data.insert_temp(menu_id(), (key, menu)));
}

fn toggle(ctx: &egui::Context, player: &mut Player, menu: Menu) {
    let next = if open_menu(ctx, player.key()) == menu {
        Menu::None
    } else {
        menu
    };
    set_menu(ctx, player, next);
}

/// Where each panel hangs from, this frame.
#[derive(Default)]
pub struct Anchors {
    alert: Option<Rect>,
    gain: Option<Rect>,
    sounds: Option<Rect>,
    apps: Option<Rect>,
    quality: Option<Rect>,
    viewers: Option<Rect>,
}

// --- The bar's buttons ---

/// Right to left after "Atualizar": the quality picker, "Ganho", "Sons", "Apps".
pub fn text_buttons(ui: &mut Ui, row: &mut Row<'_>, player: &mut Player, anchors: &mut Anchors) {
    let open = open_menu(ui.ctx(), player.key());
    if let Some(layers) = player.quality_layers() {
        let label =
            admin::quality_button_label(layers, player.quality_choice(), player.current_layer());
        let expanded = open == Menu::Quality;
        let (rect, clicked) = text_button(ui, row, "quality", &label, "Qualidade", false, expanded);
        anchors.quality = Some(rect);
        if clicked {
            toggle(ui.ctx(), player, Menu::Quality);
        }
    }
    let moderates = player.can_moderate();
    if moderates {
        let percent = player.gain_percent();
        let label = admin::gain_button_label(percent);
        let tip = "Ganho do som para todos (só admin)";
        let expanded = open == Menu::Gain;
        let (rect, clicked) = text_button(ui, row, "gain", &label, tip, percent != 100, expanded);
        anchors.gain = Some(rect);
        if clicked {
            toggle(ui.ctx(), player, Menu::Gain);
        }
    }
    if let Some(rows) = player.muted_app_rows() {
        let label = muted::muted_apps_button_label(&rows);
        let tip = "Silenciar um app desta live só pra você";
        let boosted = rows.iter().any(|row| row.muted);
        let expanded = open == Menu::Sounds;
        let (rect, clicked) = text_button(ui, row, "sounds", &label, tip, boosted, expanded);
        anchors.sounds = Some(rect);
        if clicked {
            toggle(ui.ctx(), player, Menu::Sounds);
        }
    }
    if player.can_take_remote() {
        let tip = "Controlar o PC de quem transmite, sem precisar que a pessoa permita (só admin)";
        let (_, clicked) = text_button(ui, row, "take-remote", "Assumir controle", tip, false, false);
        if clicked {
            player.take_remote();
        }
    }
    if player.remote.status == crate::player::remote::RemoteStatus::Active {
        let tip = "Devolver o controle a quem transmite";
        let (_, clicked) = text_button(ui, row, "remote", "Soltar controle", tip, true, false);
        if clicked {
            player.release_remote();
        }
    }
    if !moderates {
        return;
    }
    if let Some(rows) = player.app_audio_rows() {
        let label = admin::app_audio_button_label(&rows);
        let tip = "Som de cada app desta live (só admin)";
        let boosted = rows.iter().any(|row| row.disabled);
        let expanded = open == Menu::Apps;
        let (rect, clicked) = text_button(ui, row, "apps", &label, tip, boosted, expanded);
        anchors.apps = Some(rect);
        if clicked {
            toggle(ui.ctx(), player, Menu::Apps);
        }
    }
}

/// `.gain-btn` / `.quality-btn`: a tile with bold 12 px text.
fn text_button(
    ui: &mut Ui,
    row: &mut Row<'_>,
    id: &str,
    label: &str,
    tip: &str,
    boosted: bool,
    expanded: bool,
) -> (Rect, bool) {
    let font = theme::font(12.0, Weight::Bold);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x
        + 20.0;
    let rect = row.take(width);
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("player-text", id)),
            Sense::click(),
        )
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let lit = response.hovered() || expanded;
    let fill = if lit { theme::BG_ACTIVE } else { TILE };
    let color = match (boosted, lit) {
        (true, _) => BOOSTED,
        (false, true) => theme::TEXT,
        (false, false) => PLAYER_TEXT,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, color);
    (rect, response.clicked())
}

/// Right to left before the video button: "Encerrar", the bell, "assistir oculto".
pub fn admin_buttons(ui: &mut Ui, row: &mut Row<'_>, player: &mut Player, anchors: &mut Anchors) {
    if player.can_moderate() {
        let tip = "Encerrar esta transmissão";
        if row.button(ui, "end-stream", Icon::EndStream, tip, ButtonLook::Danger) {
            player.end_stream();
        }
        let tip = "Tocar um alerta para quem está transmitindo";
        let look = if player.alert_locked() {
            ButtonLook::Disabled
        } else {
            ButtonLook::Plain
        };
        let (rect, clicked) = row.button_rect(ui, "alert", Icon::Bell, tip, look);
        anchors.alert = Some(rect);
        if clicked {
            toggle(ui.ctx(), player, Menu::Alert);
        }
    }
    if !player.watch.is_admin {
        return;
    }
    let (icon, tip, look) = if player.is_hidden() {
        (
            Icon::Hidden,
            "Assistindo oculto: ninguém vê que você está aqui. Clique para aparecer.",
            ButtonLook::Off,
        )
    } else {
        (
            Icon::Seen,
            "Assistir oculto: sumir da lista e da contagem de espectadores",
            ButtonLook::Plain,
        )
    };
    if row.button(ui, "hide", icon, tip, look) {
        player.toggle_hidden();
    }
}

/// "Quem está na sala", at `left` right after the status text.
pub fn viewers_button(
    ui: &mut Ui,
    left: f32,
    center_y: f32,
    player: &mut Player,
    anchors: &mut Anchors,
) {
    let look = if open_menu(ui.ctx(), player.key()) == Menu::Viewers {
        ButtonLook::Active
    } else {
        ButtonLook::Plain
    };
    let mut right = left + BUTTON.x;
    let mut row = Row {
        right: &mut right,
        center_y,
    };
    let (rect, clicked) = row.button_rect(ui, "viewers", Icon::People, "Quem está na sala", look);
    anchors.viewers = Some(rect);
    if clicked {
        toggle(ui.ctx(), player, Menu::Viewers);
    }
}

// --- The open panel ---

/// Draws the open panel over everything; a click elsewhere or Esc closes it.
pub fn show_open_menu(ui: &mut Ui, player: &mut Player, anchors: &Anchors) {
    let ctx = ui.ctx().clone();
    let menu = open_menu(&ctx, player.key());
    let anchor = match menu {
        Menu::None => return,
        Menu::Alert => anchors.alert,
        Menu::Gain => anchors.gain,
        Menu::Sounds => anchors.sounds,
        Menu::Apps => anchors.apps,
        Menu::Quality => anchors.quality,
        Menu::Viewers => anchors.viewers,
    };
    // Its button went away (the live ended, it is your own…): so does the panel.
    let Some(anchor) = anchor else {
        set_menu(&ctx, player, Menu::None);
        return;
    };
    if menu == Menu::Viewers {
        player.poll_viewers();
    }
    let size = match menu {
        Menu::Alert => alert_size(),
        Menu::Gain => gain_size(ui),
        Menu::Sounds => sounds_size(ui, player),
        Menu::Apps => apps_size(ui, player),
        Menu::Quality => quality_size(ui, player),
        Menu::Viewers | Menu::None => viewers_size(ui, player),
    };
    // Every panel lines up with its button's right edge, but "Na sala" with its left.
    let x = if menu == Menu::Viewers {
        anchor.left()
    } else {
        anchor.right() - size.x
    };
    let rect = Rect::from_min_size(pos2(x, anchor.top() - POP_GAP - size.y), size);
    let mut picked = false;
    egui::Area::new(Id::NULL.with(("janja-player-pop", menu)))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .show(&ctx, |ui| {
            ui.set_min_size(size);
            paint_pop(ui, rect);
            picked = match menu {
                Menu::Alert => alert_pop(ui, rect, player),
                Menu::Gain => gain_pop(ui, rect, player),
                Menu::Sounds => sounds_pop(ui, rect, player),
                Menu::Apps => apps_pop(ui, rect, player),
                Menu::Quality => quality_pop(ui, rect, player),
                Menu::Viewers => viewers_pop(ui, rect, player),
                Menu::None => false,
            };
        });
    let pressed_outside = ctx.input(|input| {
        input.pointer.any_pressed()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|pos| !rect.contains(pos) && !anchor.contains(pos))
    });
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if picked || pressed_outside || escape {
        set_menu(&ctx, player, Menu::None);
    }
}

fn paint_pop(ui: &Ui, rect: Rect) {
    let shadow = epaint::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(128),
    };
    let painter = ui.painter();
    painter.add(shadow.as_shape(rect, CornerRadius::same(8)));
    painter.rect(
        rect,
        CornerRadius::same(8),
        POP,
        Stroke::new(1.0, Color32::from_white_alpha(15)),
        egui::StrokeKind::Outside,
    );
}

fn click_area(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> egui::Response {
    ui.interact(rect, Id::NULL.with(("janja-pop-item", id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `.gain-title`: 13 px bold. Returns its height.
fn title(ui: &Ui, pos: Pos2, text: &str) -> f32 {
    ui.painter().text(
        pos,
        Align2::LEFT_TOP,
        text,
        theme::font(13.0, Weight::Bold),
        POP_TEXT,
    );
    16.0
}

fn hint_galley(ui: &Ui, width: f32, text: &str) -> Arc<Galley> {
    ui.painter().layout(
        text.to_owned(),
        theme::font(12.0, Weight::Regular),
        HINT,
        width,
    )
}

/// `.gain-hint`: wrapped 12 px gray. Returns its height.
fn hint(ui: &Ui, pos: Pos2, width: f32, text: &str) -> f32 {
    let galley = hint_galley(ui, width, text);
    let height = galley.size().y;
    ui.painter().galley(pos, galley, HINT);
    height
}

// "Tocar para quem transmite"

const ALERT_WIDTH: f32 = 210.0;
const ALERT_OPTION: f32 = 30.0;

fn alert_size() -> Vec2 {
    let options = ALERT_ITEMS.len() as f32;
    vec2(
        ALERT_WIDTH,
        12.0 + 16.0 + 10.0 + options * ALERT_OPTION + (options - 1.0) * 4.0 + 12.0,
    )
}

/// Returns whether a sound was picked (the panel then closes).
fn alert_pop(ui: &mut Ui, rect: Rect, player: &mut Player) -> bool {
    let inner = rect.shrink(12.0);
    let mut y = inner.top() + title(ui, inner.left_top(), "Tocar para quem transmite") + 10.0;
    for (sound, label) in ALERT_ITEMS {
        let option = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), ALERT_OPTION));
        let response = click_area(ui, option, sound);
        let (fill, color) = if response.hovered() {
            (theme::BG_ACTIVE, theme::TEXT)
        } else {
            (ROW, POP_TEXT)
        };
        ui.painter()
            .rect_filled(option, CornerRadius::same(4), fill);
        ui.painter().text(
            pos2(option.left() + 10.0, option.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::font(13.0, Weight::Semibold),
            color,
        );
        if response.clicked() {
            player.play_alert(sound);
            return true;
        }
        y += ALERT_OPTION + 4.0;
    }
    false
}

// "Ganho para todos"

const GAIN_WIDTH: f32 = 240.0;
const GAIN_HINT: &str = "Aumenta o som desta live para todo mundo que assiste.";
const PRESET_HEIGHT: f32 = 25.0;

fn gain_size(ui: &Ui) -> Vec2 {
    let hint = hint_galley(ui, GAIN_WIDTH - 24.0, GAIN_HINT).size().y;
    vec2(
        GAIN_WIDTH,
        12.0 + 16.0 + 2.0 + hint + 10.0 + 27.0 + 6.0 + 14.0 + 12.0 + PRESET_HEIGHT + 12.0,
    )
}

fn gain_pop(ui: &mut Ui, rect: Rect, player: &mut Player) -> bool {
    let inner = rect.shrink(12.0);
    let mut y = inner.top() + title(ui, inner.left_top(), "Ganho para todos") + 2.0;
    y += hint(ui, pos2(inner.left(), y), inner.width(), GAIN_HINT) + 10.0;
    ui.painter().text(
        pos2(inner.left(), y),
        Align2::LEFT_TOP,
        format!("{}%", player.gain_percent()),
        theme::font(22.0, Weight::Bold),
        theme::TEXT,
    );
    y += 27.0 + 6.0;
    gain_slider(
        ui,
        Rect::from_min_size(pos2(inner.left(), y + 5.0), vec2(inner.width(), 4.0)),
        player,
    );
    y += 14.0 + 12.0;

    let count = GAIN_PRESETS.len() as f32;
    let width = (inner.width() - 6.0 * (count - 1.0)) / count;
    for (index, preset) in GAIN_PRESETS.into_iter().enumerate() {
        let left = inner.left() + index as f32 * (width + 6.0);
        let button = Rect::from_min_size(pos2(left, y), vec2(width, PRESET_HEIGHT));
        let response = click_area(ui, button, ("gain-preset", preset));
        let (fill, color) = if response.hovered() {
            (theme::BG_ACTIVE, theme::TEXT)
        } else {
            (ROW, theme::TEXT_MUTED)
        };
        ui.painter()
            .rect_filled(button, CornerRadius::same(4), fill);
        ui.painter().text(
            button.center(),
            Align2::CENTER_CENTER,
            admin::gain_preset_label(preset),
            theme::font(12.0, Weight::Semibold),
            color,
        );
        if response.clicked() {
            player.set_gain_percent(preset, true);
        }
    }
    false
}

/// `.gain-slider`: 0–1000 % in steps of 10, yellow up to the thumb.
fn gain_slider(ui: &Ui, track: Rect, player: &mut Player) {
    let response = ui.interact(
        track.expand2(vec2(7.0, 8.0)),
        Id::NULL.with("janja-gain-slider"),
        Sense::click_and_drag(),
    );
    let moved = response.dragged() || response.clicked() || response.drag_stopped();
    if moved && let Some(pos) = response.interact_pointer_pos() {
        let fraction = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        let steps = (fraction * MAX_GAIN_PERCENT as f32 / GAIN_STEP_PERCENT as f32).round();
        let done = response.clicked() || response.drag_stopped();
        player.set_gain_percent(steps as u32 * GAIN_STEP_PERCENT, done);
    }
    let fraction = player.gain_percent() as f32 / MAX_GAIN_PERCENT as f32;
    let fill_x = track.left() + track.width() * fraction;
    let painter = ui.painter();
    painter.rect_filled(track, CornerRadius::same(2), Color32::from_white_alpha(41));
    painter.rect_filled(
        Rect::from_min_max(track.min, pos2(fill_x, track.bottom())),
        CornerRadius::same(2),
        BOOSTED,
    );
    let thumb = pos2(fill_x, track.center().y);
    painter.circle_filled(thumb + vec2(0.0, 1.0), 8.0, Color32::from_black_alpha(80));
    painter.circle_filled(thumb, 7.0, Color32::WHITE);
}

// "Apps nesta live"

const APPS_WIDTH: f32 = 260.0;
const APPS_HINT: &str =
    "Desligar tira o som do app para todos. Quem transmite não é avisado; vale até a live acabar.";
const APP_ROW: f32 = 30.0;
const APPS_LIST_MAX: f32 = 220.0;

fn apps_list_height(rows: usize) -> f32 {
    if rows == 0 {
        return 15.0;
    }
    (rows as f32 * APP_ROW + (rows as f32 - 1.0) * 4.0).min(APPS_LIST_MAX)
}

fn apps_size(ui: &Ui, player: &Player) -> Vec2 {
    let hint = hint_galley(ui, APPS_WIDTH - 24.0, APPS_HINT).size().y;
    let rows = player.app_audio_rows().map_or(0, |rows| rows.len());
    vec2(
        APPS_WIDTH,
        12.0 + 16.0 + 2.0 + hint + 10.0 + apps_list_height(rows) + 12.0,
    )
}

fn apps_pop(ui: &mut Ui, rect: Rect, player: &mut Player) -> bool {
    let inner = rect.shrink(12.0);
    let mut y = inner.top() + title(ui, inner.left_top(), "Apps nesta live") + 2.0;
    y += hint(ui, pos2(inner.left(), y), inner.width(), APPS_HINT) + 10.0;
    let rows = player.app_audio_rows().unwrap_or_default();
    if rows.is_empty() {
        ui.painter().text(
            pos2(inner.left(), y),
            Align2::LEFT_TOP,
            "Nenhum app com som agora.",
            theme::font(12.0, Weight::Regular),
            HINT,
        );
        return false;
    }
    let list = Rect::from_min_size(
        pos2(inner.left(), y),
        vec2(inner.width(), apps_list_height(rows.len())),
    );
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list));
    egui::ScrollArea::vertical()
        .id_salt("janja-apps-list")
        .max_height(list.height())
        .auto_shrink([false, false])
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for row in &rows {
                app_row(ui, row, player);
            }
        });
    false
}

fn app_row(ui: &mut Ui, row: &AppAudioRow, player: &mut Player) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), APP_ROW), Sense::hover());
    let wanted = player.app_audio_pending(&row.exe);
    let disabled = wanted.unwrap_or(row.disabled);
    ui.painter().rect_filled(rect, CornerRadius::same(4), ROW);
    let toggle = Rect::from_min_size(
        pos2(rect.right() - 4.0 - 68.0, rect.top() + 4.0),
        vec2(68.0, rect.height() - 8.0),
    );
    let name_color = if disabled { HINT } else { theme::TEXT };
    let name = paint_text(
        ui,
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.name,
        theme::font(13.0, Weight::Semibold),
        name_color,
        toggle.left() - 16.0 - rect.left(),
    );
    if disabled {
        // Out of the live: struck through, so the list reads as "what everyone hears".
        ui.painter().hline(
            name.x_range(),
            name.center().y,
            Stroke::new(1.0, name_color),
        );
    }
    let waiting = wanted.is_some();
    let label = match (waiting, disabled) {
        (true, _) => "…",
        (false, true) => "Religar",
        (false, false) => "Desligar",
    };
    let response = ui
        .interact(
            toggle,
            Id::NULL.with(("janja-app-toggle", &row.exe)),
            Sense::click(),
        )
        .on_hover_text(format!("{label} o som de {}", row.name));
    let hovered = response.hovered() && !waiting;
    let fill = match (hovered, disabled) {
        (true, true) => GREEN_ACTIVE,
        (true, false) => theme::RED_ACTIVE,
        (false, _) => theme::BG_ACTIVE,
    };
    let alpha = if waiting { 0.6 } else { 1.0 };
    ui.painter()
        .rect_filled(toggle, CornerRadius::same(4), fill.gamma_multiply(alpha));
    ui.painter().text(
        toggle.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font(12.0, Weight::Semibold),
        theme::TEXT.gamma_multiply(alpha),
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() && !waiting {
        player.set_app_audio_disabled(&row.exe, !disabled);
    }
}

// "Sons desta live"

const SOUNDS_HINT: &str = "Silenciar tira o som do app só pra você; os outros continuam ouvindo.";

fn sounds_size(ui: &Ui, player: &Player) -> Vec2 {
    let hint = hint_galley(ui, APPS_WIDTH - 24.0, SOUNDS_HINT).size().y;
    let rows = player.muted_app_rows().map_or(0, |rows| rows.len());
    vec2(
        APPS_WIDTH,
        12.0 + 16.0 + 2.0 + hint + 10.0 + apps_list_height(rows) + 12.0,
    )
}

fn sounds_pop(ui: &mut Ui, rect: Rect, player: &mut Player) -> bool {
    let inner = rect.shrink(12.0);
    let mut y = inner.top() + title(ui, inner.left_top(), "Sons desta live") + 2.0;
    y += hint(ui, pos2(inner.left(), y), inner.width(), SOUNDS_HINT) + 10.0;
    let rows = player.muted_app_rows().unwrap_or_default();
    if rows.is_empty() {
        ui.painter().text(
            pos2(inner.left(), y),
            Align2::LEFT_TOP,
            "Nenhum app com som agora.",
            theme::font(12.0, Weight::Regular),
            HINT,
        );
        return false;
    }
    let list = Rect::from_min_size(
        pos2(inner.left(), y),
        vec2(inner.width(), apps_list_height(rows.len())),
    );
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list));
    egui::ScrollArea::vertical()
        .id_salt("janja-sounds-list")
        .max_height(list.height())
        .auto_shrink([false, false])
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for row in &rows {
                sound_row(ui, row, player);
            }
        });
    false
}

/// Like an "Apps" row, but the choice is this viewer's alone, so it takes at once.
fn sound_row(ui: &mut Ui, row: &MutedAppRow, player: &mut Player) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), APP_ROW), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), ROW);
    let toggle = Rect::from_min_size(
        pos2(rect.right() - 4.0 - 68.0, rect.top() + 4.0),
        vec2(68.0, rect.height() - 8.0),
    );
    let name_color = if row.muted { HINT } else { theme::TEXT };
    let name = paint_text(
        ui,
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.name,
        theme::font(13.0, Weight::Semibold),
        name_color,
        toggle.left() - 16.0 - rect.left(),
    );
    if row.muted {
        ui.painter().hline(
            name.x_range(),
            name.center().y,
            Stroke::new(1.0, name_color),
        );
    }
    let label = if row.muted { "Ouvir" } else { "Silenciar" };
    let response = ui
        .interact(
            toggle,
            Id::NULL.with(("janja-sound-toggle", &row.exe)),
            Sense::click(),
        )
        .on_hover_text(format!("{label} {}", row.name));
    let fill = match (response.hovered(), row.muted) {
        (true, true) => GREEN_ACTIVE,
        (true, false) => theme::RED_ACTIVE,
        (false, _) => theme::BG_ACTIVE,
    };
    ui.painter()
        .rect_filled(toggle, CornerRadius::same(4), fill);
    ui.painter().text(
        toggle.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font(12.0, Weight::Semibold),
        theme::TEXT,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() {
        player.set_app_muted(&row.exe, !row.muted);
    }
}

// Quality

const QUALITY_ITEM: f32 = 30.0;

fn quality_size(ui: &Ui, player: &Player) -> Vec2 {
    let Some(layers) = player.quality_layers() else {
        return vec2(180.0, 12.0);
    };
    let items = admin::quality_items(layers, player.quality_choice(), player.current_layer());
    let measure = |text: &str, weight| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme::font(13.0, weight), Color32::WHITE)
            .size()
            .x
    };
    let widest = items
        .iter()
        .map(|item| {
            measure(&item.label, Weight::Semibold) + 12.0 + measure(&item.detail, Weight::Regular)
        })
        .fold(0.0, f32::max);
    vec2(
        (widest + 18.0 + 12.0).max(180.0),
        12.0 + items.len() as f32 * QUALITY_ITEM,
    )
}

/// Returns whether a version was picked (the panel then closes).
fn quality_pop(ui: &mut Ui, rect: Rect, player: &mut Player) -> bool {
    let Some(layers) = player.quality_layers() else {
        return true;
    };
    let items = admin::quality_items(layers, player.quality_choice(), player.current_layer());
    let inner = rect.shrink(6.0);
    let mut picked: Option<QualityChoice> = None;
    for (index, item) in items.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(inner.left(), inner.top() + index as f32 * QUALITY_ITEM),
            vec2(inner.width(), QUALITY_ITEM),
        );
        let response = click_area(ui, row, ("quality", index));
        let (fill, color) = if item.selected {
            (theme::BLURPLE, Color32::WHITE)
        } else if response.hovered() {
            (theme::BG_HOVER, theme::TEXT)
        } else {
            (Color32::TRANSPARENT, theme::TEXT_MUTED)
        };
        ui.painter().rect_filled(row, CornerRadius::same(4), fill);
        ui.painter().text(
            pos2(row.left() + 9.0, row.center().y),
            Align2::LEFT_CENTER,
            &item.label,
            theme::font(13.0, Weight::Semibold),
            color,
        );
        ui.painter().text(
            pos2(row.right() - 9.0, row.center().y),
            Align2::RIGHT_CENTER,
            &item.detail,
            theme::font(13.0, Weight::Regular),
            color.gamma_multiply(0.7),
        );
        if response.clicked() {
            picked = Some(item.choice);
        }
    }
    let Some(choice) = picked else {
        return false;
    };
    player.select_quality(choice);
    true
}

// "Na sala"

const VIEWERS_WIDTH: f32 = 320.0;
const VIEWERS_HEAD: f32 = 27.0;
const VIEWER_ROW: f32 = 40.0;
const VIEWERS_MESSAGE: f32 = 30.0;
const CONTROL_BUTTON: Vec2 = Vec2::new(104.0, 26.0);

fn viewers_size(ui: &Ui, player: &Player) -> Vec2 {
    let list = match player.viewer_entries() {
        Some(entries) if !entries.is_empty() => entries.len() as f32 * VIEWER_ROW,
        _ => VIEWERS_MESSAGE,
    };
    // `max-height: min(340px, 60vh)`.
    let max = 340.0f32.min(ui.ctx().content_rect().height() * 0.6);
    vec2(VIEWERS_WIDTH, (12.0 + VIEWERS_HEAD + list).min(max))
}

fn viewers_pop(ui: &mut Ui, rect: Rect, player: &mut Player) -> bool {
    let inner = rect.shrink(6.0);
    let entries = player.viewer_entries();
    let head = pos2(inner.left() + 8.0, inner.top() + 6.0);
    let head_font = theme::font(11.0, Weight::Bold);
    let label = ui.painter().text(
        head,
        Align2::LEFT_TOP,
        "NA SALA",
        head_font.clone(),
        theme::TEXT_DIM,
    );
    if let Some(entries) = &entries {
        ui.painter().text(
            pos2(label.right() + 8.0, head.y),
            Align2::LEFT_TOP,
            entries.len().to_string(),
            head_font,
            theme::TEXT_DIM,
        );
    }
    let list = Rect::from_min_max(pos2(inner.left(), inner.top() + VIEWERS_HEAD), inner.max);
    let entries = match entries {
        None => return viewers_message(ui, list, "Carregando…"),
        Some(entries) if entries.is_empty() => {
            return viewers_message(ui, list, "Ninguém por aqui.");
        }
        Some(entries) => entries,
    };
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list));
    egui::ScrollArea::vertical()
        .id_salt("janja-viewers-list")
        .max_height(list.height())
        .auto_shrink([false, false])
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for entry in &entries {
                if let Some(choice) = viewer_row(ui, entry) {
                    player.remote.choice = Some(choice);
                }
            }
        });
    false
}

fn viewers_message(ui: &Ui, list: Rect, text: &str) -> bool {
    ui.painter().text(
        pos2(list.left() + 8.0, list.top() + 6.0),
        Align2::LEFT_TOP,
        text,
        theme::font(13.0, Weight::Regular),
        HINT,
    );
    false
}

fn viewer_row(ui: &mut Ui, entry: &admin::ViewerEntry) -> Option<ControlChoice> {
    let (row, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), VIEWER_ROW), Sense::hover());
    if response.hovered() {
        ui.painter()
            .rect_filled(row, CornerRadius::same(4), theme::BG_HOVER);
    }
    let center = pos2(row.left() + 8.0 + 14.0, row.center().y);
    let color = entry.color_seed.as_deref().map_or(NO_ID_AVATAR, color_for);
    ui.painter().circle_filled(center, 14.0, color);
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        &entry.initial,
        theme::font(12.0, Weight::Bold),
        Color32::WHITE,
    );
    let text_left = center.x + 14.0 + 10.0;
    let offer = entry.control.as_ref();
    let button_width = if offer.is_some() { CONTROL_BUTTON.x + 8.0 } else { 0.0 };
    let width = row.right() - 8.0 - button_width - text_left;
    paint_text(
        ui,
        pos2(text_left, row.center().y + 1.0),
        Align2::LEFT_BOTTOM,
        &entry.name,
        theme::font(14.0, Weight::Semibold),
        theme::TEXT,
        width,
    );
    paint_text(
        ui,
        pos2(text_left, row.center().y + 1.0),
        Align2::LEFT_TOP,
        entry.detail,
        theme::font(12.0, Weight::Regular),
        HINT,
        width,
    );
    let offer = offer?;
    let button = Rect::from_min_size(
        pos2(row.right() - 8.0 - CONTROL_BUTTON.x, row.center().y - CONTROL_BUTTON.y / 2.0),
        CONTROL_BUTTON,
    );
    let (label, tip, fill) = if offer.in_control {
        ("Tirar controle", "Tomar de volta o mouse e o teclado", theme::RED_ACTIVE)
    } else {
        ("Dar controle", "Deixar essa pessoa usar seu mouse e teclado na área transmitida", theme::BLURPLE)
    };
    let clicked = ui
        .put(button, egui::Button::new(egui::RichText::new(label).size(12.0).color(Color32::WHITE)).fill(fill))
        .on_hover_text(tip)
        .clicked();
    clicked.then(|| {
        if offer.in_control {
            ControlChoice::TakeBack
        } else {
            ControlChoice::Give { user_id: offer.user_id.clone(), name: entry.name.clone() }
        }
    })
}

// --- "Estatísticas" ---

/// `isStatsShortcut`: Ctrl+Shift+S.
pub fn stats_shortcut(ui: &Ui) -> bool {
    ui.input_mut(|input| {
        input.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::S)
    })
}

/// The read-only panel in the player's top-left corner.
pub fn stats_panel(ui: &Ui, player_rect: Rect, player: &mut Player) {
    let Some(lines) = player.stats_lines() else {
        return;
    };
    let galley = ui.painter().layout(
        lines.join("\n"),
        egui::FontId::monospace(12.0),
        Color32::from_rgb(0xe6, 0xe6, 0xe6),
        (player_rect.width() - 36.0).max(1.0),
    );
    let panel = Rect::from_min_size(
        player_rect.min + vec2(8.0, 8.0),
        galley.size() + vec2(20.0, 16.0),
    );
    let painter = ui.painter().with_clip_rect(player_rect);
    painter.rect_filled(panel, CornerRadius::same(6), Color32::from_black_alpha(184));
    painter.galley(panel.min + vec2(10.0, 8.0), galley, Color32::WHITE);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(500));
}
