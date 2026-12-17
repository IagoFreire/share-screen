//! "Salas de voz" (voiceUi.ts): the rooms under the channel list, and the dock above the
//! user panel with the microphone, the headset, noise suppression and their panels.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

use super::theme::{self, Weight};
use super::voice_panel::{self, PanelState, UserMenu, paint_rotated_icon};
use super::widgets::{Icon, paint_avatar, paint_icon, paint_text};
use crate::relay::ActiveBroadcast;
use crate::voice::devices::DeviceKind;
use crate::voice::level::speaking_level;
use crate::voice::protocol::{ROOM_NAME_MAX, VoiceMember, VoiceRoomInfo};
use crate::voice::session::VoiceSession;

const ROW_HEIGHT: f32 = 32.0;
const MEMBER_INDENT: f32 = 32.0;
const AVATAR_SIZE: f32 = 24.0;
/// How fast a ring dims once someone stops talking, per frame.
const RING_FADE_PER_FRAME: f32 = 0.03;
const DOCK_PADDING: egui::Vec2 = vec2(8.0, 6.0);
const LIVE_ROW_HEIGHT: f32 = 2.0 + 32.0 + 8.0;
const MIC_ERROR_HEIGHT: f32 = 4.0 + 16.0 + 8.0;
const CONTROL_HEIGHT: f32 = 32.0;
const CTL_WIDTH: f32 = 34.0;
const CHEVRON_WIDTH: f32 = 18.0;
const PULSE_SECONDS: f64 = 1.8;
const NOISE_ON: Color32 = Color32::from_rgb(0xa3, 0xab, 0xff);
const POWER_OFF_CONFIRM: &str =
    "Desativar as salas de voz para todos? Todas as salas abertas serão fechadas.";

/// What the window asks of the voice session.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceAction {
    Create(String),
    Join(String),
    Leave,
    Delete(String),
    SetEnabled(bool),
    ToggleMute,
    ToggleDeafen,
    SetNoise(bool),
    SetDevice(DeviceKind, String),
    SetInputGain(f32),
    SetSensitivity(f32),
    SetUserVolume(String, f32),
    ToggleMicTest,
    TestOutput,
    /// A device panel opened: list the devices (and end the mic test, if it was elsewhere).
    OpenPanel(DeviceKind),
    /// The panels closed: the mic test ends with them, as in Discord.
    ClosePanel,
    PickLive {
        room_id: String,
        slot: u8,
    },
}

/// The lives the player can open right now, for the members' "AO VIVO" badges.
pub struct Lives<'a> {
    pub broadcasts: &'a [ActiveBroadcast],
    pub watching: Option<(&'a str, u8)>,
}

/// What the voice UI remembers between frames.
#[derive(Clone, Default)]
struct UiState {
    creating: bool,
    name: String,
    focus_name: bool,
    panel: Option<DeviceKind>,
    panel_state: PanelState,
    menu: Option<UserMenu>,
    /// How lit each seat's ring was last frame.
    rings: Vec<(u8, f32)>,
}

fn state_id() -> Id {
    Id::NULL.with("voice-ui")
}

fn load(ctx: &egui::Context) -> UiState {
    ctx.data_mut(|data| data.get_temp::<UiState>(state_id()).unwrap_or_default())
}

fn store(ctx: &egui::Context, state: UiState) {
    ctx.data_mut(|data| data.insert_temp(state_id(), state));
}

/// Turned off, voice rooms vanish for everyone but admins, who keep the section to turn
/// them back on.
pub fn section_visible(session: &VoiceSession) -> bool {
    let state = session.state();
    state.enabled || state.is_admin
}

/// `window.confirm`: the system's OK / Cancelar box over the window.
fn ask(text: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IDOK, MB_OKCANCEL, MB_TASKMODAL, MessageBoxW};
    use windows::core::PCWSTR;
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Janja".encode_utf16().chain(Some(0)).collect();
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the call.
    let answer = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OKCANCEL | MB_TASKMODAL,
        )
    };
    answer == IDOK
}

/// A paragraph that wraps (`.vc-empty`, `.vc-error`).
fn paragraph(ui: &mut Ui, text: &str, font: FontId, color: Color32, margin: (f32, f32)) {
    let width = ui.available_width() - 16.0;
    let galley = ui
        .painter()
        .layout(text.to_owned(), font, color, width.max(1.0));
    ui.add_space(margin.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width + 16.0, galley.size().y), Sense::hover());
    ui.painter()
        .galley(pos2(rect.left() + 8.0, rect.top()), galley, color);
    ui.add_space(margin.1);
}

/// The sidebar section, drawn inside the channel list's scroll area.
pub fn show_section(ui: &mut Ui, session: &VoiceSession, lives: &Lives<'_>) -> Option<VoiceAction> {
    let ctx = ui.ctx().clone();
    let mut state = load(&ctx);
    let voice = session.state();
    if !voice.enabled {
        state.creating = false;
    }
    let mut action = section_head(ui, voice.enabled, voice.is_admin, &mut state);
    if state.creating
        && let Some(name) = create_box(ui, &mut state)
    {
        action = Some(VoiceAction::Create(name));
    }
    if voice.enabled {
        let speaking = speaking_level();
        let mut rings = std::mem::take(&mut state.rings);
        for room in &voice.rooms {
            let here = voice.room_id.as_deref() == Some(room.id.as_str());
            if here {
                rings = room
                    .members
                    .iter()
                    .map(|member| {
                        let shown = rings
                            .iter()
                            .find(|(slot, _)| *slot == member.slot)
                            .map_or(0.0, |(_, level)| *level);
                        let level = session
                            .level_of(member.slot)
                            .max(shown - RING_FADE_PER_FRAME);
                        (member.slot, level)
                    })
                    .collect();
            }
            let row = RoomRow {
                room,
                here,
                is_admin: voice.is_admin,
                self_id: voice.user_id.as_deref(),
                rings: if here { &rings } else { &[] },
                speaking,
                lives,
            };
            if let Some(picked) = room_row(ui, &row, &mut state) {
                action = Some(picked);
            }
            ui.add_space(2.0);
        }
        state.rings = rings;
        if !voice.connected {
            paragraph(
                ui,
                "Conectando à voz…",
                theme::font(13.0, Weight::Regular),
                theme::TEXT_DIM,
                (4.0, 4.0),
            );
        }
    } else {
        paragraph(
            ui,
            "Desativadas para todos. Só admins veem esta seção.",
            theme::font(13.0, Weight::Regular),
            theme::TEXT_DIM,
            (4.0, 4.0),
        );
    }
    if let Some(error) = &voice.error {
        paragraph(
            ui,
            error,
            theme::font(12.0, Weight::Regular),
            theme::ERROR,
            (4.0, 8.0),
        );
    }
    if let Some(menu) = state.menu.clone() {
        let (open, picked) =
            voice_panel::show_user_menu(&ctx, &menu, session.user_volume(&menu.user_id));
        if !open {
            state.menu = None;
        }
        action = picked.or(action);
    }
    if voice.room_id.is_some() {
        ctx.request_repaint();
    }
    store(&ctx, state);
    action
}

/// `.vc-add`: an 18 px icon button.
fn head_button(ui: &mut Ui, rect: Rect, icon: Icon, label: &str, color: Color32) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with(("vc-head", label)), Sense::click())
        .on_hover_text(label);
    let color = if response.hovered() {
        theme::TEXT
    } else {
        color
    };
    paint_icon(ui, icon, rect, color);
    response.clicked()
}

fn section_head(
    ui: &mut Ui,
    enabled: bool,
    is_admin: bool,
    state: &mut UiState,
) -> Option<VoiceAction> {
    ui.add_space(12.0);
    let width = ui.available_width();
    let (head, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    ui.add_space(4.0);
    paint_text(
        ui,
        pos2(head.left() + 8.0, head.center().y),
        Align2::LEFT_CENTER,
        "SALAS DE VOZ",
        theme::font(11.0, Weight::Bold),
        theme::TEXT_DIM,
        head.width() - 60.0,
    );
    let mut right = head.right() - 4.0;
    let mut action = None;
    if enabled {
        let add = Rect::from_min_size(pos2(right - 18.0, head.top()), vec2(18.0, 18.0));
        right = add.left() - 6.0;
        if head_button(ui, add, Icon::Plus, "Criar sala", theme::TEXT_DIM) {
            state.creating = !state.creating;
            state.name.clear();
            state.focus_name = state.creating;
        }
    }
    if is_admin {
        let power = Rect::from_min_size(pos2(right - 18.0, head.top()), vec2(18.0, 18.0));
        let (label, color) = if enabled {
            ("Desativar salas de voz para todos", theme::TEXT_DIM)
        } else {
            ("Ativar salas de voz para todos", theme::RED)
        };
        if head_button(ui, power, Icon::Power, label, color) && (!enabled || ask(POWER_OFF_CONFIRM))
        {
            action = Some(VoiceAction::SetEnabled(!enabled));
        }
    }
    action
}

/// The new room's name; Enter creates it (and the server puts you in it), Esc gives up.
fn create_box(ui: &mut Ui, state: &mut UiState) -> Option<String> {
    let width = ui.available_width();
    let (field, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    ui.painter().rect(
        field,
        CornerRadius::same(4),
        theme::BG_DEEP,
        Stroke::new(1.0, theme::BLURPLE),
        StrokeKind::Inside,
    );
    let edit = egui::TextEdit::singleline(&mut state.name)
        .frame(egui::Frame::NONE)
        .char_limit(ROOM_NAME_MAX)
        .font(theme::font(14.0, Weight::Regular))
        .text_color(theme::TEXT)
        .hint_text(RichText::new("Nome da sala").color(theme::TEXT_DIM))
        .desired_width(field.width() - 16.0);
    let response = ui.put(field.shrink2(vec2(8.0, 7.0)), edit);
    if state.focus_name {
        response.request_focus();
        state.focus_name = false;
    }
    let (enter, escape) = ui.input(|input| {
        (
            input.key_pressed(egui::Key::Enter),
            input.key_pressed(egui::Key::Escape),
        )
    });
    let typing = response.has_focus() || response.lost_focus();
    let mut created = None;
    if typing && escape {
        state.creating = false;
    } else if response.lost_focus() && enter && !state.name.trim().is_empty() {
        created = Some(state.name.clone());
        state.creating = false;
    }
    ui.add_space(4.0);
    let (hint, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    paint_text(
        ui,
        hint.left_top(),
        Align2::LEFT_TOP,
        "Enter cria e entra · Esc cancela",
        theme::font(11.0, Weight::Regular),
        theme::TEXT_DIM,
        width,
    );
    ui.add_space(6.0);
    created
}

struct RoomRow<'a> {
    room: &'a VoiceRoomInfo,
    here: bool,
    is_admin: bool,
    self_id: Option<&'a str>,
    rings: &'a [(u8, f32)],
    speaking: f32,
    lives: &'a Lives<'a>,
}

fn room_row(ui: &mut Ui, row: &RoomRow<'_>, state: &mut UiState) -> Option<VoiceAction> {
    let room = row.room;
    let width = ui.available_width();
    let (head, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::click());
    let mut action = None;
    let mut delete_hovered = false;
    if row.is_admin {
        let delete = Rect::from_min_size(
            pos2(head.right() - 28.0, head.top() + 4.0),
            vec2(24.0, 24.0),
        );
        let label = format!("Excluir {}", room.name);
        let delete_response = ui
            .interact(
                delete,
                ui.scope_id().with(("vc-delete", &room.id)),
                Sense::click(),
            )
            .on_hover_text(&label);
        delete_hovered = delete_response.hovered();
        if delete_response.clicked() {
            let people = room.members.len();
            let who = match people {
                0 => String::new(),
                1 => " Quem está nela sai da sala.".to_owned(),
                _ => format!(" As {people} pessoas nela saem da sala."),
            };
            if ask(&format!("Excluir a sala \"{}\"?{who}", room.name)) {
                action = Some(VoiceAction::Delete(room.id.clone()));
            }
        }
    }
    let tip = if row.here {
        "Você está nesta sala".to_owned()
    } else {
        format!("Entrar em {}", room.name)
    };
    let response = response.on_hover_text(tip);
    let color = if row.here {
        theme::TEXT
    } else if response.hovered() || delete_hovered {
        theme::TEXT_MUTED
    } else {
        theme::TEXT_DIM
    };
    let fill = if row.here {
        theme::BG_ACTIVE
    } else if response.hovered() || delete_hovered {
        theme::BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(head, CornerRadius::same(4), fill);
    // The bin shows while the row is hovered (`.vc-room:hover > .vc-room-delete`).
    if row.is_admin && (response.hovered() || delete_hovered) {
        let delete = Rect::from_min_size(
            pos2(head.right() - 28.0, head.top() + 4.0),
            vec2(24.0, 24.0),
        );
        let color = if delete_hovered {
            theme::RED
        } else {
            theme::TEXT_DIM
        };
        paint_icon(
            ui,
            Icon::Trash,
            Rect::from_center_size(delete.center(), vec2(16.0, 16.0)),
            color,
        );
    }
    let icon = Rect::from_center_size(
        pos2(head.left() + 8.0 + 9.0, head.center().y),
        vec2(18.0, 18.0),
    );
    paint_icon(ui, Icon::VoiceRoom, icon, color);
    let name_right = head.right() - if row.is_admin { 32.0 } else { 8.0 };
    paint_text(
        ui,
        pos2(icon.right() + 6.0, head.center().y),
        Align2::LEFT_CENTER,
        &room.name,
        theme::font(14.0, Weight::Regular),
        color,
        name_right - icon.right() - 6.0,
    );
    if response.clicked() && !row.here && !delete_hovered {
        action = Some(VoiceAction::Join(room.id.clone()));
    }
    if room.members.is_empty() {
        return action;
    }
    ui.add_space(2.0);
    for member in &room.members {
        if let Some(picked) = member_line(ui, member, row, state) {
            action = Some(picked);
        }
    }
    ui.add_space(4.0);
    action
}

fn member_line(
    ui: &mut Ui,
    member: &VoiceMember,
    row: &RoomRow<'_>,
    state: &mut UiState,
) -> Option<VoiceAction> {
    let width = ui.available_width();
    let (line, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
    let mut badge_left = line.right();
    let mut action = None;
    if member.live {
        let (left, picked) = live_badge(ui, line, member, row);
        badge_left = left - 4.0;
        action = picked;
    }
    let rect = Rect::from_min_max(line.min, pos2(badge_left, line.bottom()));
    let is_self = row.self_id == Some(member.user_id.as_str());
    let level = row
        .rings
        .iter()
        .find(|(slot, _)| *slot == member.slot)
        .map_or(0.0, |(_, level)| *level);
    let is_speaking = level > row.speaking;
    let mut color = if is_speaking {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    if !is_self {
        let response = ui
            .interact(
                rect,
                ui.scope_id().with(("vc-member", &member.user_id)),
                Sense::click(),
            )
            .on_hover_text(format!("Volume de {}", member.name));
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), theme::BG_HOVER);
            if !is_speaking {
                color = theme::TEXT_MUTED;
            }
        }
        if response.clicked() {
            state.menu = Some(UserMenu {
                user_id: member.user_id.clone(),
                name: member.name.clone(),
                avatar_url: member.avatar_url.clone(),
                anchor: rect,
            });
        }
    }
    let avatar = Rect::from_min_size(
        pos2(
            rect.left() + MEMBER_INDENT,
            rect.center().y - AVATAR_SIZE / 2.0,
        ),
        vec2(AVATAR_SIZE, AVATAR_SIZE),
    );
    paint_avatar(
        ui,
        avatar,
        &member.name,
        member.avatar_url.as_deref(),
        &member.user_id,
    );
    if is_speaking {
        ui.painter().circle_stroke(
            avatar.center(),
            AVATAR_SIZE / 2.0 + 2.0,
            Stroke::new(2.0, theme::GREEN),
        );
    }
    let flag = if member.deafened {
        Some(Icon::HeadsetOff)
    } else if member.muted {
        Some(Icon::MicOff)
    } else {
        None
    };
    let mut name_right = rect.right() - 8.0;
    if let Some(flag) = flag {
        let icon =
            Rect::from_center_size(pos2(name_right - 8.0, rect.center().y), vec2(16.0, 16.0));
        paint_icon(ui, flag, icon, theme::TEXT_DIM);
        name_right = icon.left() - 8.0;
    }
    paint_text(
        ui,
        pos2(avatar.right() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        &member.name,
        theme::font(14.0, Weight::Regular),
        color,
        name_right - avatar.right() - 8.0,
    );
    action
}

/// "AO VIVO" by someone broadcasting to the room: it opens the live when the player can
/// reach it, and only says so otherwise. Returns its left edge.
fn live_badge(
    ui: &mut Ui,
    line: Rect,
    member: &VoiceMember,
    row: &RoomRow<'_>,
) -> (f32, Option<VoiceAction>) {
    let room_id = format!("voice:{}", row.room.id);
    let broadcast = row.lives.broadcasts.iter().find(|candidate| {
        candidate.room_id == room_id && candidate.presenter_id.as_deref() == Some(&member.user_id)
    });
    let galley = ui.painter().layout_no_wrap(
        "AO VIVO".to_owned(),
        theme::font(10.0, Weight::Bold),
        Color32::WHITE,
    );
    let size = galley.size() + vec2(12.0, 4.0);
    let badge = Rect::from_min_size(
        pos2(line.right() - 8.0 - size.x, line.center().y - size.y / 2.0),
        size,
    );
    let id = ui.scope_id().with(("vc-live", &member.user_id));
    let Some(broadcast) = broadcast else {
        ui.interact(badge, id, Sense::hover())
            .on_hover_text("Ao vivo: entre na sala para assistir");
        ui.painter()
            .rect_filled(badge, CornerRadius::same(4), theme::RED);
        ui.painter()
            .galley(badge.min + vec2(6.0, 2.0), galley, Color32::WHITE);
        return (badge.left(), None);
    };
    let is_watching = row.lives.watching == Some((room_id.as_str(), broadcast.slot));
    let tip = if row.self_id == Some(member.user_id.as_str()) {
        "Ver sua live (enquanto estiver aberta, ela usa sua internet)".to_owned()
    } else {
        format!("Assistir {}", member.name)
    };
    let response = ui.interact(badge, id, Sense::click()).on_hover_text(tip);
    let scale = if response.is_pointer_button_down_on() {
        0.95
    } else {
        1.0
    };
    let drawn = Rect::from_center_size(badge.center(), badge.size() * scale);
    let fill = if response.hovered() {
        Color32::from_rgb(0xff, 0x49, 0x4d)
    } else {
        theme::RED
    };
    if is_watching {
        ui.painter().rect_stroke(
            drawn,
            CornerRadius::same(4),
            Stroke::new(2.0, theme::TEXT),
            StrokeKind::Outside,
        );
    }
    ui.painter().rect_filled(drawn, CornerRadius::same(4), fill);
    ui.painter().text(
        drawn.center(),
        Align2::CENTER_CENTER,
        "AO VIVO",
        theme::font(10.0 * scale, Weight::Bold),
        Color32::WHITE,
    );
    let action = response.clicked().then(|| VoiceAction::PickLive {
        room_id: broadcast.room_id.clone(),
        slot: broadcast.slot,
    });
    (badge.left(), action)
}

/// How tall the dock is; nothing while voice rooms are off.
pub fn dock_height(session: &VoiceSession) -> f32 {
    let voice = session.state();
    if !voice.enabled {
        return 0.0;
    }
    let mut height = 2.0 * DOCK_PADDING.y + CONTROL_HEIGHT + 1.0;
    if voice.room().is_some() {
        height += LIVE_ROW_HEIGHT;
    }
    if voice.mic_error.is_some() {
        height += MIC_ERROR_HEIGHT;
    }
    height
}

/// The dock and, above it, the open device panel.
pub fn show_dock(ui: &mut Ui, rect: Rect, session: &VoiceSession) -> Option<VoiceAction> {
    let ctx = ui.ctx().clone();
    let mut state = load(&ctx);
    let voice = session.state();
    if !voice.enabled {
        if state.panel.take().is_some() {
            store(&ctx, state);
            return Some(VoiceAction::ClosePanel);
        }
        return None;
    }
    ui.painter().rect_filled(rect, 0.0, theme::BG_PANEL);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, Color32::from_white_alpha(10)),
    );
    let inner = rect.shrink2(DOCK_PADDING);
    let mut top = inner.top();
    let mut action = None;
    if let Some(room) = voice.room() {
        let row = Rect::from_min_size(
            pos2(inner.left() + 2.0, top + 2.0),
            vec2(inner.width() - 4.0, 32.0),
        );
        if connected_row(ui, row, &room.name, voice.noise_active) {
            action = Some(VoiceAction::Leave);
        }
        top += LIVE_ROW_HEIGHT;
    }
    if let Some(error) = &voice.mic_error {
        paint_text(
            ui,
            pos2(inner.left() + 8.0, top + 4.0),
            Align2::LEFT_TOP,
            error,
            theme::font(12.0, Weight::Regular),
            theme::ERROR,
            inner.width() - 16.0,
        );
        top += MIC_ERROR_HEIGHT;
    }
    let controls =
        Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), CONTROL_HEIGHT));
    if let Some(picked) = control_row(ui, controls, session, &mut state) {
        action = Some(picked);
    }
    if let Some(kind) = state.panel {
        let (panel, picked) = voice_panel::show_panel(
            &ctx,
            kind,
            rect.left() + 8.0,
            rect.width() - 16.0,
            rect.top() - 8.0,
            session,
            &mut state.panel_state,
        );
        if picked.is_some() {
            action = picked;
        }
        let outside = ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !panel.contains(pos) && !rect.contains(pos))
        });
        if outside {
            state.panel = None;
            action = Some(VoiceAction::ClosePanel);
        }
        // The meter under the sensitivity mark moves with the voice.
        ctx.request_repaint();
    }
    store(&ctx, state);
    action
}

/// "Voz conectada" and the room; returns true when "Sair da sala" is clicked.
fn connected_row(ui: &mut Ui, row: Rect, room_name: &str, noise_active: bool) -> bool {
    let dot = pos2(row.left() + 4.0, row.center().y);
    let time = ui.input(|input| input.time);
    let phase = ((time % PULSE_SECONDS) / PULSE_SECONDS) as f32;
    if phase < 0.7 {
        let grown = phase / 0.7;
        ui.painter().circle_filled(
            dot,
            4.0 + 6.0 * grown,
            Color32::from_rgba_unmultiplied(35, 165, 90, (153.0 * (1.0 - grown)) as u8),
        );
    }
    ui.painter().circle_filled(dot, 4.0, theme::GREEN);
    ui.ctx().request_repaint();

    let hangup = Rect::from_min_size(pos2(row.right() - 32.0, row.top()), vec2(32.0, 32.0));
    let mut text_right = hangup.left() - 8.0;
    if noise_active {
        let galley = ui.painter().layout_no_wrap(
            "RNNOISE".to_owned(),
            theme::font(10.0, Weight::Bold),
            NOISE_ON,
        );
        let tag = Rect::from_min_size(
            pos2(
                text_right - galley.size().x - 12.0,
                row.center().y - galley.size().y / 2.0 - 2.0,
            ),
            galley.size() + vec2(12.0, 4.0),
        );
        ui.painter().rect_filled(
            tag,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(88, 101, 242, 46),
        );
        ui.painter()
            .galley(tag.min + vec2(6.0, 2.0), galley, NOISE_ON);
        ui.interact(tag, ui.scope_id().with("vc-noise-tag"), Sense::hover())
            .on_hover_text("Cancelamento de ruído ligado (RNNoise)");
        text_right = tag.left() - 8.0;
    }
    let text_left = dot.x + 4.0 + 8.0;
    paint_text(
        ui,
        pos2(text_left, row.center().y - 1.0),
        Align2::LEFT_BOTTOM,
        "Voz conectada",
        theme::font(13.0, Weight::Bold),
        theme::GREEN,
        text_right - text_left,
    );
    paint_text(
        ui,
        pos2(text_left, row.center().y + 1.0),
        Align2::LEFT_TOP,
        room_name,
        theme::font(12.0, Weight::Regular),
        theme::TEXT_MUTED,
        text_right - text_left,
    );
    let response = ui
        .interact(hangup, ui.scope_id().with("vc-hangup"), Sense::click())
        .on_hover_text("Sair da sala");
    let color = if response.hovered() {
        ui.painter()
            .rect_filled(hangup, CornerRadius::same(8), theme::RED);
        Color32::WHITE
    } else {
        theme::TEXT_MUTED
    };
    paint_icon(
        ui,
        Icon::Hangup,
        Rect::from_center_size(hangup.center(), vec2(20.0, 20.0)),
        color,
    );
    response.clicked()
}

fn control_row(
    ui: &mut Ui,
    row: Rect,
    session: &VoiceSession,
    state: &mut UiState,
) -> Option<VoiceAction> {
    let voice = session.state();
    let mic_off = voice.muted || voice.deafened;
    let mut action = None;
    let mic = Rect::from_min_size(row.min, vec2(CTL_WIDTH + CHEVRON_WIDTH, CONTROL_HEIGHT));
    let mic_pair = Pair {
        kind: DeviceKind::Input,
        off: mic_off,
        label: if mic_off {
            "Ativar microfone"
        } else {
            "Silenciar microfone"
        },
        icon: if mic_off { Icon::MicOff } else { Icon::Mic },
        toggle: VoiceAction::ToggleMute,
    };
    if let Some(picked) = control_pair(ui, mic, &mic_pair, state) {
        action = Some(picked);
    }
    let headset = Rect::from_min_size(pos2(mic.right() + 6.0, row.top()), mic.size());
    let headset_pair = Pair {
        kind: DeviceKind::Output,
        off: voice.deafened,
        label: if voice.deafened {
            "Ativar áudio"
        } else {
            "Desativar áudio"
        },
        icon: if voice.deafened {
            Icon::HeadsetOff
        } else {
            Icon::Headset
        },
        toggle: VoiceAction::ToggleDeafen,
    };
    if let Some(picked) = control_pair(ui, headset, &headset_pair, state) {
        action = Some(picked);
    }
    let noise = Rect::from_min_size(
        pos2(row.right() - CTL_WIDTH, row.top()),
        vec2(CTL_WIDTH, CONTROL_HEIGHT),
    );
    let label = if voice.noise_suppression {
        "Cancelamento de ruído: ligado"
    } else {
        "Cancelamento de ruído: desligado"
    };
    let response = ui
        .interact(noise, ui.scope_id().with("vc-noise"), Sense::click())
        .on_hover_text(label);
    ui.painter()
        .rect_filled(noise, CornerRadius::same(8), Color32::from_white_alpha(10));
    let color = if response.hovered() {
        theme::TEXT
    } else if voice.noise_suppression {
        NOISE_ON
    } else {
        theme::TEXT_MUTED
    };
    paint_icon(
        ui,
        Icon::Wave,
        Rect::from_center_size(noise.center(), vec2(19.0, 19.0)),
        color,
    );
    if response.clicked() {
        action = Some(VoiceAction::SetNoise(!voice.noise_suppression));
    }
    action
}

struct Pair {
    kind: DeviceKind,
    off: bool,
    label: &'static str,
    icon: Icon,
    toggle: VoiceAction,
}

/// `.vc-pair`: the toggle and, beside it, the chevron that opens its panel.
fn control_pair(ui: &mut Ui, rect: Rect, pair: &Pair, state: &mut UiState) -> Option<VoiceAction> {
    let ctl = Rect::from_min_size(rect.min, vec2(CTL_WIDTH, CONTROL_HEIGHT));
    let chevron = Rect::from_min_max(pos2(ctl.right(), rect.top()), rect.max);
    let options = match pair.kind {
        DeviceKind::Input => "Opções de entrada",
        DeviceKind::Output => "Opções de saída",
    };
    let ctl_response = ui
        .interact(
            ctl,
            ui.scope_id().with(("vc-ctl", pair.label)),
            Sense::click(),
        )
        .on_hover_text(pair.label);
    let chevron_response = ui
        .interact(
            chevron,
            ui.scope_id().with(("vc-chevron", options)),
            Sense::click(),
        )
        .on_hover_text(options);
    let open = state.panel == Some(pair.kind);
    let hovered = ctl_response.hovered() || chevron_response.hovered();
    let fill = if pair.off {
        Color32::from_rgba_unmultiplied(242, 63, 67, 41)
    } else if hovered || open {
        theme::BG_HOVER
    } else {
        Color32::from_white_alpha(10)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let ctl_color = if pair.off {
        theme::RED
    } else if ctl_response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    paint_icon(
        ui,
        pair.icon,
        Rect::from_center_size(ctl.center(), vec2(19.0, 19.0)),
        ctl_color,
    );
    let chevron_color = if chevron_response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    paint_rotated_icon(
        ui,
        Icon::Chevron,
        Rect::from_center_size(chevron.center(), vec2(16.0, 16.0)),
        chevron_color,
        open,
    );
    if ctl_response.clicked() {
        return Some(pair.toggle.clone());
    }
    if chevron_response.clicked() {
        state.panel_state = PanelState::default();
        if open {
            state.panel = None;
            return Some(VoiceAction::ClosePanel);
        }
        state.panel = Some(pair.kind);
        return Some(VoiceAction::OpenPanel(pair.kind));
    }
    None
}
