//! The voice panels (voiceSettings.ts, voiceControls.ts, voiceUserMenu.ts): what the
//! dock's chevrons open above it, and "Volume do usuário" beside a person in a room,
//! drawn with the app's own controls.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Sense, Shadow, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

use super::theme::{self, Weight};
use super::voice_rooms::VoiceAction;
use super::widgets::{Icon, paint_avatar, paint_icon, paint_text};
use crate::voice::devices::{AudioDevice, DeviceKind};
use crate::voice::level::{LEVEL_FLOOR_DB, level_of_db};
use crate::voice::session::{MicTest, VoiceSession};

const PANEL_PADDING: egui::Vec2 = vec2(12.0, 14.0);
const PANEL_GAP: f32 = 16.0;
const FIELD_GAP: f32 = 8.0;
const LABEL_HEIGHT: f32 = 14.0;
const PICKER_HEIGHT: f32 = 36.0;
const OPTION_HEIGHT: f32 = 30.0;
const LIST_MAX_HEIGHT: f32 = 196.0;
const SLIDER_HEIGHT: f32 = 16.0;
const SENSE_HEIGHT: f32 = 20.0;
const TOGGLE_TITLE_HEIGHT: f32 = 17.0;
const SWITCH_WIDTH: f32 = 38.0;
const SWITCH_GAP: f32 = 10.0;
const SENSE_HINT: &str = "Abaixo da marca, você não transmite.";
const NOISE_HINT: &str = "RNNoise, open source, roda no seu PC";
const MIC_TEST_HINT: &str = "Você se ouve como os outros te ouvem.";
const OUTPUT_TEST_HINT: &str = "Toca um som curto no dispositivo escolhido.";
const USER_VOLUME_HINT: &str = "Só muda como você ouve essa pessoa.";
const TEST_HEIGHT: f32 = 34.0;
const MENU_WIDTH: f32 = 224.0;
const MENU_GAP: f32 = 8.0;
const AMBER: Color32 = Color32::from_rgb(0xf0, 0xb2, 0x32);
const NOTCH: Color32 = Color32::from_rgba_premultiplied(115, 115, 115, 115);

fn card_shadow() -> Shadow {
    Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(128),
    }
}

/// `.vc-popover`'s and `.vc-usermenu`'s box.
pub(super) fn paint_card(ui: &Ui, rect: Rect) {
    let painter = ui.painter();
    painter.add(card_shadow().as_shape(rect, CornerRadius::same(8)));
    painter.rect(
        rect,
        CornerRadius::same(8),
        theme::BG_DEEP,
        Stroke::new(1.0, Color32::from_white_alpha(15)),
        StrokeKind::Outside,
    );
}

fn label(ui: &Ui, pos: Pos2, text: &str) {
    paint_text(
        ui,
        pos,
        Align2::LEFT_TOP,
        &text.to_uppercase(),
        theme::font(11.0, Weight::Bold),
        theme::TEXT_DIM,
        400.0,
    );
}

/// `.vc-hint`: small and dim, wrapping like the page's text does.
fn hint(ui: &Ui, pos: Pos2, text: &str, width: f32) {
    let galley = ui.painter().layout(
        text.to_owned(),
        theme::font(11.0, Weight::Regular),
        theme::TEXT_DIM,
        width.max(1.0),
    );
    ui.painter().galley(pos, galley, theme::TEXT_DIM);
}

/// How tall `hint` draws `text` at `width`.
fn hint_height(ctx: &egui::Context, text: &str, width: f32) -> f32 {
    ctx.fonts_mut(|fonts| {
        fonts
            .layout(
                text.to_owned(),
                theme::font(11.0, Weight::Regular),
                theme::TEXT_DIM,
                width.max(1.0),
            )
            .size()
            .y
    })
}

fn readout(ui: &Ui, right_top: Pos2, text: &str) {
    paint_text(
        ui,
        right_top,
        Align2::RIGHT_TOP,
        text,
        theme::font(12.0, Weight::Semibold),
        theme::TEXT_MUTED,
        100.0,
    );
}

/// What the panel keeps between frames.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct PanelState {
    pub picker_open: bool,
}

fn picker_list_height(devices: &[AudioDevice]) -> f32 {
    (devices.len() as f32 * OPTION_HEIGHT + 8.0).min(LIST_MAX_HEIGHT)
}

fn picker_field_height(devices: &[AudioDevice], open: bool) -> f32 {
    let list = if open && !devices.is_empty() {
        picker_list_height(devices)
    } else {
        0.0
    };
    LABEL_HEIGHT + FIELD_GAP + PICKER_HEIGHT + list
}

fn toggle_height(ctx: &egui::Context, width: f32) -> f32 {
    TOGGLE_TITLE_HEIGHT + hint_height(ctx, NOISE_HINT, width - SWITCH_WIDTH - SWITCH_GAP)
}

fn content_height(
    ctx: &egui::Context,
    kind: DeviceKind,
    devices: &[AudioDevice],
    open: bool,
    width: f32,
) -> f32 {
    let picker = picker_field_height(devices, open);
    match kind {
        DeviceKind::Input => {
            let volume = LABEL_HEIGHT + FIELD_GAP + SLIDER_HEIGHT;
            let sense = LABEL_HEIGHT
                + FIELD_GAP
                + SENSE_HEIGHT
                + FIELD_GAP
                + hint_height(ctx, SENSE_HINT, width);
            let test = TEST_HEIGHT + 6.0 + hint_height(ctx, MIC_TEST_HINT, width);
            picker + volume + sense + toggle_height(ctx, width) + test + 4.0 * PANEL_GAP
        }
        DeviceKind::Output => {
            picker + TEST_HEIGHT + 6.0 + hint_height(ctx, OUTPUT_TEST_HINT, width) + PANEL_GAP
        }
    }
}

/// The open device panel, `bottom` being 8 px above the dock. Returns the panel's rect
/// (for clicks outside it) and what was asked.
pub fn show_panel(
    ctx: &egui::Context,
    kind: DeviceKind,
    left: f32,
    width: f32,
    bottom: f32,
    session: &VoiceSession,
    state: &mut PanelState,
) -> (Rect, Option<VoiceAction>) {
    let devices = session.devices(kind);
    let inner_width = width - 2.0 * PANEL_PADDING.x;
    let height =
        content_height(ctx, kind, devices, state.picker_open, inner_width) + 2.0 * PANEL_PADDING.y;
    let rect = Rect::from_min_size(pos2(left, bottom - height), vec2(width, height));
    let mut action = None;
    egui::Area::new(Id::NULL.with(("voice-panel", kind == DeviceKind::Input)))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(ctx.content_rect());
            paint_card(ui, rect);
            ui.interact(rect, ui.scope_id().with("block"), Sense::click());
            let inner = rect.shrink2(PANEL_PADDING);
            action = match kind {
                DeviceKind::Input => input_panel(ui, inner, session, state),
                DeviceKind::Output => output_panel(ui, inner, session, state),
            };
        });
    (rect, action)
}

fn input_panel(
    ui: &mut Ui,
    inner: Rect,
    session: &VoiceSession,
    state: &mut PanelState,
) -> Option<VoiceAction> {
    let voice = session.state();
    let mut top = inner.top();
    let mut action = picker_field(ui, inner, &mut top, DeviceKind::Input, session, state);
    top += PANEL_GAP;
    if let Some(gain) = volume_field(
        ui,
        inner.left(),
        inner.width(),
        &mut top,
        "Volume do microfone",
        voice.input_gain,
    ) {
        action = Some(VoiceAction::SetInputGain(gain));
    }
    top += PANEL_GAP;
    if let Some(db) = sensitivity_field(ui, inner, &mut top, voice.sensitivity_db, session) {
        action = Some(VoiceAction::SetSensitivity(db));
    }
    top += PANEL_GAP;
    let row = Rect::from_min_size(
        pos2(inner.left(), top),
        vec2(inner.width(), toggle_height(ui.ctx(), inner.width())),
    );
    let text_width = row.width() - SWITCH_WIDTH - SWITCH_GAP;
    paint_text(
        ui,
        pos2(row.left(), row.top()),
        Align2::LEFT_TOP,
        "Cancelamento de ruído",
        theme::font(13.0, Weight::Bold),
        theme::TEXT,
        text_width,
    );
    hint(
        ui,
        pos2(row.left(), row.top() + TOGGLE_TITLE_HEIGHT),
        NOISE_HINT,
        text_width,
    );
    let switch = Rect::from_min_size(
        pos2(row.right() - SWITCH_WIDTH, row.center().y - 11.0),
        vec2(SWITCH_WIDTH, 22.0),
    );
    if toggle_switch(ui, switch, voice.noise_suppression) {
        action = Some(VoiceAction::SetNoise(!voice.noise_suppression));
    }
    top = row.bottom() + PANEL_GAP;
    let testing = voice.mic_test != MicTest::Off;
    let label = if testing {
        "Parar teste"
    } else {
        "Testar microfone"
    };
    if test_row(ui, inner, top, label, testing, MIC_TEST_HINT) {
        action = Some(VoiceAction::ToggleMicTest);
    }
    action
}

fn output_panel(
    ui: &mut Ui,
    inner: Rect,
    session: &VoiceSession,
    state: &mut PanelState,
) -> Option<VoiceAction> {
    let mut top = inner.top();
    let mut action = picker_field(ui, inner, &mut top, DeviceKind::Output, session, state);
    top += PANEL_GAP;
    let playing = session.state().output_test;
    let label = if playing {
        "Tocando…"
    } else {
        "Testar saída"
    };
    if test_row(ui, inner, top, label, false, OUTPUT_TEST_HINT) {
        action = Some(VoiceAction::TestOutput);
    }
    action
}

fn picker_field(
    ui: &mut Ui,
    inner: Rect,
    top: &mut f32,
    kind: DeviceKind,
    session: &VoiceSession,
    state: &mut PanelState,
) -> Option<VoiceAction> {
    let title = match kind {
        DeviceKind::Input => "Dispositivo de entrada",
        DeviceKind::Output => "Dispositivo de saída",
    };
    label(ui, pos2(inner.left(), *top), title);
    *top += LABEL_HEIGHT + FIELD_GAP;
    let devices = session.devices(kind);
    let selected = session.chosen_device(kind);
    let shown = devices
        .iter()
        .find(|device| Some(&device.id) == selected.as_ref())
        .map_or("Procurando dispositivos…", |device| device.label.as_str());
    let button = Rect::from_min_size(pos2(inner.left(), *top), vec2(inner.width(), PICKER_HEIGHT));
    let response = ui.interact(
        button,
        ui.scope_id().with(("picker", title)),
        Sense::click(),
    );
    let open = state.picker_open && !devices.is_empty();
    let border = if open {
        theme::BLURPLE
    } else if response.hovered() {
        Color32::from_white_alpha(41)
    } else {
        Color32::from_white_alpha(15)
    };
    let radius = if open {
        CornerRadius {
            nw: 4,
            ne: 4,
            sw: 0,
            se: 0,
        }
    } else {
        CornerRadius::same(4)
    };
    ui.painter().rect(
        button,
        radius,
        theme::BG_SIDEBAR,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    paint_text(
        ui,
        pos2(button.left() + 10.0, button.center().y),
        Align2::LEFT_CENTER,
        shown,
        theme::font(13.0, Weight::Regular),
        theme::TEXT,
        button.width() - 10.0 - 32.0,
    );
    let chevron = Rect::from_center_size(
        pos2(button.right() - 6.0 - 9.0, button.center().y),
        vec2(18.0, 18.0),
    );
    paint_rotated_icon(ui, Icon::Dropdown, chevron, theme::TEXT_DIM, open);
    if response.clicked() {
        state.picker_open = !state.picker_open;
    }
    *top = button.bottom();
    if !open {
        return None;
    }
    let list = Rect::from_min_size(
        pos2(inner.left(), *top),
        vec2(inner.width(), picker_list_height(devices)),
    );
    *top = list.bottom();
    ui.painter().rect(
        list,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 4,
            se: 4,
        },
        theme::BG_SIDEBAR,
        Stroke::new(1.0, theme::BLURPLE),
        StrokeKind::Inside,
    );
    let mut picked = None;
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink(4.0)));
    egui::ScrollArea::vertical()
        .id_salt(("picker-list", title))
        .max_height(list.height() - 8.0)
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for device in devices {
                let (row, response) =
                    ui.allocate_exact_size(vec2(list.width() - 8.0, OPTION_HEIGHT), Sense::click());
                let is_selected = Some(&device.id) == selected.as_ref();
                let response = response.on_hover_text(&device.label);
                let color = if response.hovered() {
                    ui.painter()
                        .rect_filled(row, CornerRadius::same(3), theme::BG_HOVER);
                    theme::TEXT
                } else if is_selected {
                    theme::TEXT
                } else {
                    theme::TEXT_MUTED
                };
                paint_text(
                    ui,
                    pos2(row.left() + 8.0, row.center().y),
                    Align2::LEFT_CENTER,
                    &device.label,
                    theme::font(13.0, Weight::Regular),
                    color,
                    row.width() - 16.0 - if is_selected { 24.0 } else { 0.0 },
                );
                if is_selected {
                    let check = Rect::from_center_size(
                        pos2(row.right() - 8.0 - 8.0, row.center().y),
                        vec2(16.0, 16.0),
                    );
                    paint_icon(ui, Icon::Check, check, theme::BLURPLE);
                }
                if response.clicked() {
                    picked = Some(device.id.clone());
                }
            }
        });
    let picked = picked?;
    state.picker_open = false;
    (Some(&picked) != selected.as_ref()).then_some(VoiceAction::SetDevice(kind, picked))
}

/// The chevrons point up when closed and turn over when open.
pub fn paint_rotated_icon(ui: &Ui, icon: Icon, rect: Rect, color: Color32, flipped: bool) {
    if !flipped {
        paint_icon(ui, icon, rect, color);
        return;
    }
    egui::Image::new(icon.source())
        .tint(color)
        .rotate(std::f32::consts::PI, vec2(0.5, 0.5))
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

/// "Volume do …": 0-200 % with the 100 % notch. Returns the new value while dragged.
pub fn volume_field(
    ui: &mut Ui,
    left: f32,
    width: f32,
    top: &mut f32,
    title: &str,
    value: f32,
) -> Option<f32> {
    label(ui, pos2(left, *top), title);
    let percent = (value * 100.0).round();
    readout(ui, pos2(left + width, *top), &format!("{percent}%"));
    *top += LABEL_HEIGHT + FIELD_GAP;
    let rect = Rect::from_min_size(pos2(left, *top), vec2(width, SLIDER_HEIGHT));
    *top = rect.bottom();
    let response = ui.interact(
        rect,
        ui.scope_id().with(("volume", title)),
        Sense::click_and_drag(),
    );
    let fraction = (percent / 200.0).clamp(0.0, 1.0);
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 6.0));
    let split = track.left() + track.width() * fraction;
    ui.painter()
        .rect_filled(track, CornerRadius::same(3), theme::BG_ACTIVE);
    ui.painter().rect_filled(
        Rect::from_min_max(track.min, pos2(split, track.bottom())),
        CornerRadius::same(3),
        theme::BLURPLE,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(track.center(), vec2(2.0, track.height())),
        0.0,
        NOTCH,
    );
    let thumb_radius = if response.hovered() || response.dragged() {
        7.0 * 1.15
    } else {
        7.0
    };
    let thumb = pos2(
        split.clamp(rect.left() + 7.0, rect.right() - 7.0),
        rect.center().y,
    );
    ui.painter().circle_filled(
        thumb + vec2(0.0, 1.0),
        thumb_radius + 1.0,
        Color32::from_black_alpha(80),
    );
    ui.painter()
        .circle_filled(thumb, thumb_radius, Color32::WHITE);
    let pointer = response.interact_pointer_pos()?;
    if !(response.dragged() || response.clicked()) {
        return None;
    }
    let picked = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * 200.0;
    let picked = picked.round() / 100.0;
    (picked != value).then_some(picked)
}

fn sensitivity_field(
    ui: &mut Ui,
    inner: Rect,
    top: &mut f32,
    db: f32,
    session: &VoiceSession,
) -> Option<f32> {
    label(ui, pos2(inner.left(), *top), "Sensibilidade");
    readout(ui, pos2(inner.right(), *top), &format!("{db} dB"));
    *top += LABEL_HEIGHT + FIELD_GAP;
    let bar = Rect::from_min_size(pos2(inner.left(), *top), vec2(inner.width(), SENSE_HEIGHT));
    *top = bar.bottom() + FIELD_GAP;
    hint(ui, pos2(inner.left(), *top), SENSE_HINT, inner.width());
    *top += hint_height(ui.ctx(), SENSE_HINT, inner.width());

    let mark = level_of_db(db);
    let split = bar.left() + bar.width() * mark;
    let radius = CornerRadius::same(4);
    let painter = ui.painter_at(bar);
    painter.rect_filled(
        bar,
        radius,
        Color32::from_rgba_unmultiplied(240, 178, 50, 41),
    );
    painter.rect_filled(
        Rect::from_min_max(pos2(split, bar.top()), bar.max),
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 4,
            se: 4,
        },
        Color32::from_rgba_unmultiplied(35, 165, 90, 41),
    );
    let level = session.input_level().clamp(0.0, 1.0);
    let lit = bar.left() + bar.width() * level;
    let lit_painter = ui.painter_at(Rect::from_min_max(bar.min, pos2(lit, bar.bottom())));
    lit_painter.rect_filled(bar, radius, AMBER);
    lit_painter.rect_filled(
        Rect::from_min_max(pos2(split, bar.top()), bar.max),
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 4,
            se: 4,
        },
        theme::GREEN,
    );
    let thumb = Rect::from_center_size(
        pos2(
            split.clamp(bar.left() + 3.0, bar.right() - 3.0),
            bar.center().y,
        ),
        vec2(6.0, SENSE_HEIGHT),
    );
    ui.painter().rect(
        thumb,
        CornerRadius::same(3),
        Color32::WHITE,
        Stroke::new(1.0, Color32::from_black_alpha(89)),
        StrokeKind::Outside,
    );
    let response = ui
        .interact(
            bar,
            ui.scope_id().with("sensitivity"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let pointer = response.interact_pointer_pos()?;
    if !(response.dragged() || response.clicked()) {
        return None;
    }
    let fraction = ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
    let picked = (LEVEL_FLOOR_DB * (1.0 - fraction)).round();
    (picked != db).then_some(picked)
}

/// `.vc-switch`. Returns true when clicked.
fn toggle_switch(ui: &mut Ui, rect: Rect, on: bool) -> bool {
    let response = ui.interact(rect, ui.scope_id().with("switch"), Sense::click());
    let track = if on { theme::GREEN } else { theme::BG_ACTIVE };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(11), track);
    let shift = ui.ctx().animate_bool(response.id, on) * 16.0;
    ui.painter().circle_filled(
        pos2(rect.left() + 3.0 + 8.0 + shift, rect.center().y),
        8.0,
        Color32::WHITE,
    );
    response.clicked()
}

/// `.vc-test` stretched across the panel, with its hint under it.
fn test_row(ui: &mut Ui, inner: Rect, top: f32, text: &str, active: bool, note: &str) -> bool {
    let button = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), TEST_HEIGHT));
    let response = ui.interact(button, ui.scope_id().with(("test", note)), Sense::click());
    let fill = match (active, response.hovered()) {
        (true, true) => theme::RED_ACTIVE,
        (true, false) => theme::RED,
        (false, true) => theme::BLURPLE_HOVER,
        (false, false) => theme::BLURPLE,
    };
    ui.painter()
        .rect_filled(button, CornerRadius::same(4), fill);
    ui.painter().text(
        button.center(),
        Align2::CENTER_CENTER,
        text,
        theme::font(13.0, Weight::Semibold),
        Color32::WHITE,
    );
    hint(
        ui,
        pos2(inner.left(), button.bottom() + 6.0),
        note,
        inner.width(),
    );
    response.clicked()
}

/// Whom "Volume do usuário" is open for.
#[derive(Clone, PartialEq)]
pub struct UserMenu {
    pub user_id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    /// The person's row.
    pub anchor: Rect,
}

/// Beside the row, kept inside the window. Returns whether it stays open, and a new volume.
pub fn show_user_menu(
    ctx: &egui::Context,
    menu: &UserMenu,
    volume: f32,
) -> (bool, Option<VoiceAction>) {
    let screen = ctx.content_rect();
    let hint_lines = hint_height(ctx, USER_VOLUME_HINT, MENU_WIDTH - 24.0);
    let height =
        12.0 + 32.0 + 12.0 + LABEL_HEIGHT + FIELD_GAP + SLIDER_HEIGHT + 8.0 + hint_lines + 12.0;
    let left = (menu.anchor.right() + MENU_GAP)
        .min(screen.right() - MENU_WIDTH - MENU_GAP)
        .max(MENU_GAP);
    let top = menu
        .anchor
        .top()
        .min(screen.bottom() - height - MENU_GAP)
        .max(MENU_GAP);
    let rect = Rect::from_min_size(pos2(left, top), vec2(MENU_WIDTH, height));
    let mut action = None;
    egui::Area::new(Id::NULL.with("voice-user-menu"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            paint_card(ui, rect);
            ui.interact(rect, ui.scope_id().with("block"), Sense::click());
            let inner = rect.shrink(12.0);
            let avatar = Rect::from_min_size(inner.min, vec2(32.0, 32.0));
            paint_avatar(
                ui,
                avatar,
                &menu.name,
                menu.avatar_url.as_deref(),
                &menu.user_id,
            );
            paint_text(
                ui,
                pos2(avatar.right() + 10.0, avatar.center().y),
                Align2::LEFT_CENTER,
                &menu.name,
                theme::font(15.0, Weight::Bold),
                theme::TEXT,
                inner.width() - 42.0,
            );
            let mut field_top = avatar.bottom() + 12.0;
            if let Some(value) = volume_field(
                ui,
                inner.left(),
                inner.width(),
                &mut field_top,
                "Volume do usuário",
                volume,
            ) {
                action = Some(VoiceAction::SetUserVolume(menu.user_id.clone(), value));
            }
            hint(
                ui,
                pos2(inner.left(), field_top + 8.0),
                USER_VOLUME_HINT,
                inner.width(),
            );
        });
    let pressed_outside = ctx.input(|input| {
        input.pointer.any_pressed()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|pos| !rect.contains(pos))
    });
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    (!(pressed_outside || escape), action)
}
