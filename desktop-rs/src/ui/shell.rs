//! The "Clássico Discord" layout (views/shell.ts + desktop.css): server rail, channel
//! sidebar with the user panel, and the main area with its header and stage.

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::account_menu;
use super::going_live::Audience;
use super::theme::{self, Weight};
use super::voice_rooms::{self, Lives, VoiceAction};
use super::widgets::{
    Icon, initials, paint_avatar, paint_header_shadow, paint_icon, paint_live_badge,
    paint_paragraph, paint_text,
};
use crate::auth::User;
use crate::place::{LivePlace, PlaceKind};
use crate::relay::ActiveBroadcast;
use crate::relay::voice::VoiceState;
use crate::sidebar::{Channel, Server};
use crate::voice::session::VoiceSession;

const APP_NAME: &str = "Janja";
const RAIL_WIDTH: f32 = 72.0;
const SIDEBAR_WIDTH: f32 = 240.0;
const HEADER_HEIGHT: f32 = 48.0;
const RAIL_FACE: f32 = 48.0;
const USER_PANEL_HEIGHT: f32 = 8.0 + 32.0 + 8.0 + 36.0 + 8.0;

pub struct ShellModel<'a> {
    pub servers: &'a [Server],
    pub selected: Option<usize>,
    pub user: &'a User,
    pub voice: &'a VoiceState,
    /// Where the player is connected (the admins' lobby included).
    pub place: Option<&'a LivePlace>,
    /// Where "Transmitir" would send a live.
    pub transmit: Option<&'a LivePlace>,
    /// The broadcast on screen: (room, slot).
    pub watching: Option<(&'a str, u8)>,
    /// The extra lives open next to it, in the grid.
    pub also_watching: &'a [(&'a str, u8)],
    /// Another live fits on screen ("+" shows on the sidebar's lives).
    pub can_add_live: bool,
    /// Who is on screen, for the header ("assistindo …").
    pub watched_name: Option<&'a str>,
    /// You are live: the button ends it.
    pub is_live: bool,
    /// Who watches your live, once the relay said.
    pub audience: Option<Audience>,
    /// The app's voice rooms, once there's a session.
    pub rooms: Option<&'a VoiceSession>,
    /// The lives the player can open, for the voice rooms' "AO VIVO" badges.
    pub broadcasts: &'a [ActiveBroadcast],
    /// "Compactar vídeo" fills the main area instead of the stage.
    pub compress_open: bool,
}

pub enum ShellAction {
    SelectServer(Option<String>),
    Pick {
        room_id: String,
        slot: u8,
    },
    /// "+": open it next to what is on screen.
    AddLive {
        room_id: String,
        slot: u8,
    },
    Transmit,
    ConnectPhone,
    Logout,
    /// "Sair da live".
    Leave,
    Voice(VoiceAction),
    /// The rail's "Compactar vídeo".
    OpenCompress,
}

pub struct ShellOutput {
    pub action: Option<ShellAction>,
    /// Where the player goes, when the stage shows it.
    pub player: Option<Rect>,
    /// Where "Compactar vídeo" goes, when it is open.
    pub page: Option<Rect>,
}

fn child(ui: &mut Ui, rect: Rect) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect))
}

pub fn show(ui: &mut Ui, rect: Rect, model: &ShellModel<'_>) -> ShellOutput {
    let rail = Rect::from_min_size(rect.min, vec2(RAIL_WIDTH, rect.height()));
    let sidebar = Rect::from_min_size(
        pos2(rail.right(), rect.top()),
        vec2(SIDEBAR_WIDTH, rect.height()),
    );
    let main = Rect::from_min_max(pos2(sidebar.right(), rect.top()), rect.max);

    let mut action = None;
    action = action.or(show_rail(&mut child(ui, rail), rail, model));
    action = action.or(show_sidebar(&mut child(ui, sidebar), sidebar, model));
    let (leave, area) = show_main(&mut child(ui, main), main, model);
    let (player, page) = if model.compress_open {
        (None, area)
    } else {
        (area, None)
    };
    ShellOutput {
        action: action.or(leave),
        player,
        page,
    }
}

// --- Server rail ---

fn show_rail(ui: &mut Ui, rect: Rect, model: &ShellModel<'_>) -> Option<ShellAction> {
    ui.painter().rect_filled(rect, 0.0, theme::BG_RAIL);
    let mut action = None;
    egui::ScrollArea::vertical()
        .id_salt("rail")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.add_space(12.0);
            for (index, server) in model.servers.iter().enumerate() {
                if index > 0 {
                    ui.add_space(8.0);
                }
                let selected = !model.compress_open && model.selected == Some(index);
                if rail_item(ui, rect, server, selected) {
                    action = Some(ShellAction::SelectServer(server.guild_id.clone()));
                }
            }
            rail_separator(ui, rect);
            if rail_tool(ui, rect, model.compress_open) {
                action = Some(ShellAction::OpenCompress);
            }
            ui.add_space(12.0);
        });
    action
}

/// Discord's short line between the servers and the buttons under them.
fn rail_separator(ui: &mut Ui, rail: Rect) {
    ui.add_space(8.0);
    let (row, _) = ui.allocate_exact_size(vec2(rail.width(), 2.0), Sense::hover());
    ui.painter().rect_filled(
        Rect::from_center_size(row.center(), vec2(32.0, 2.0)),
        CornerRadius::same(1),
        theme::BG_ACTIVE,
    );
    ui.add_space(8.0);
}

/// The selection pill on the rail's left edge: half on hover, whole when selected.
fn rail_pill(ui: &Ui, rail: Rect, face: Rect, selected: bool, hovered: bool) {
    let pill = if selected {
        40.0
    } else if hovered {
        20.0
    } else {
        return;
    };
    let bar = Rect::from_center_size(pos2(rail.left() + 2.0, face.center().y), vec2(4.0, pill));
    let radius = CornerRadius {
        nw: 0,
        sw: 0,
        ne: 4,
        se: 4,
    };
    ui.painter().rect_filled(bar, radius, theme::TEXT);
}

/// "Compactar vídeo", like Discord's green buttons under the servers.
fn rail_tool(ui: &mut Ui, rail: Rect, selected: bool) -> bool {
    let (row, _) = ui.allocate_exact_size(vec2(rail.width(), RAIL_FACE), Sense::hover());
    let face = Rect::from_center_size(row.center(), vec2(RAIL_FACE, RAIL_FACE));
    let response = ui
        .interact(face, ui.scope_id().with("rail-compress"), Sense::click())
        .on_hover_text("Compactar vídeo para o Discord")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let lit = selected || response.hovered();
    rail_pill(ui, rail, face, selected, response.hovered());
    let (radius, fill, color) = if lit {
        (16, theme::GREEN, Color32::WHITE)
    } else {
        (24, theme::BG_MAIN, theme::GREEN)
    };
    ui.painter()
        .rect_filled(face, CornerRadius::same(radius), fill);
    paint_icon(
        ui,
        Icon::Compress,
        Rect::from_center_size(face.center(), vec2(24.0, 24.0)),
        color,
    );
    response.clicked()
}

fn rail_item(ui: &mut Ui, rail: Rect, server: &Server, selected: bool) -> bool {
    let (row, _) = ui.allocate_exact_size(vec2(rail.width(), RAIL_FACE), Sense::hover());
    let face = Rect::from_center_size(row.center(), vec2(RAIL_FACE, RAIL_FACE));
    let response = ui
        .interact(
            face,
            ui.scope_id().with(("rail", &server.guild_id)),
            Sense::click(),
        )
        .on_hover_text(&server.name);
    let lit = selected || response.hovered();

    rail_pill(ui, rail, face, selected, response.hovered());

    let radius = if lit { 16 } else { 24 };
    if let Some(url) = &server.icon_url {
        egui::Image::from_uri(url.clone())
            .corner_radius(radius)
            .fit_to_exact_size(face.size())
            .paint_at(ui, face);
    } else {
        let fill = if lit { theme::BLURPLE } else { theme::BG_MAIN };
        ui.painter()
            .rect_filled(face, CornerRadius::same(radius), fill);
        ui.painter().text(
            face.center(),
            Align2::CENTER_CENTER,
            initials(&server.name),
            theme::font(15.0, Weight::Semibold),
            theme::TEXT,
        );
    }
    if server.is_live() {
        let dot = pos2(face.right() + 2.0 - 7.0, face.bottom() + 2.0 - 7.0);
        ui.painter().circle_filled(dot, 7.0 + 3.0, theme::BG_RAIL);
        ui.painter().circle_filled(dot, 7.0, theme::RED);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

// --- Sidebar ---

fn show_sidebar(ui: &mut Ui, rect: Rect, model: &ShellModel<'_>) -> Option<ShellAction> {
    ui.painter().rect_filled(rect, 0.0, theme::BG_SIDEBAR);
    let server = model.selected.and_then(|index| model.servers.get(index));

    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_HEIGHT));
    paint_text(
        ui,
        pos2(head.left() + 16.0, head.center().y),
        Align2::LEFT_CENTER,
        server.map_or(APP_NAME, |server| server.name.as_str()),
        theme::font(15.0, Weight::Bold),
        theme::TEXT,
        head.width() - 32.0,
    );

    let panel = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - USER_PANEL_HEIGHT),
        rect.max,
    );
    let dock_height = model.rooms.map_or(0.0, voice_rooms::dock_height);
    let dock = Rect::from_min_max(
        pos2(rect.left(), panel.top() - dock_height),
        pos2(rect.right(), panel.top()),
    );
    let list = Rect::from_min_max(
        pos2(rect.left(), head.bottom()),
        pos2(rect.right(), dock.top()),
    );
    let mut action = show_channels(&mut child(ui, list), list, server, model);
    if let Some(rooms) = model.rooms
        && let Some(voice) = voice_rooms::show_dock(&mut child(ui, dock), dock, rooms)
    {
        action = Some(ShellAction::Voice(voice));
    }
    action = action.or(show_user_panel(&mut child(ui, panel), panel, model));
    paint_header_shadow(ui, head);
    action
}

fn show_channels(
    ui: &mut Ui,
    rect: Rect,
    server: Option<&Server>,
    model: &ShellModel<'_>,
) -> Option<ShellAction> {
    let mut action = None;
    let inner = rect.shrink2(vec2(8.0, 0.0));
    let mut ui = child(ui, inner);
    egui::ScrollArea::vertical()
        .id_salt("channels")
        .show(&mut ui, |ui| {
            ui.set_width(inner.width());
            ui.add_space(8.0);
            let Some(server) = server else {
                ui.add_space(16.0);
                let width = ui.available_width() - 16.0;
                let top = ui.cursor().min;
                let height = paint_hint(ui, pos2(top.x + 8.0, top.y), width);
                ui.allocate_exact_size(vec2(width, height), Sense::hover());
                if let Some(voice) = show_voice_rooms(ui, model) {
                    action = Some(voice);
                }
                return;
            };
            ui.add_space(12.0);
            let (category, _) = ui.allocate_exact_size(vec2(inner.width(), 15.0), Sense::hover());
            paint_text(
                ui,
                pos2(category.left() + 8.0, category.center().y),
                Align2::LEFT_CENTER,
                "CANAIS DE VOZ",
                theme::font(11.0, Weight::Bold),
                theme::TEXT_DIM,
                category.width() - 16.0,
            );
            ui.add_space(4.0);
            for channel in &server.channels {
                if let Some(picked) = channel_entry(ui, channel, model) {
                    action = Some(picked);
                }
                ui.add_space(2.0);
            }
            if let Some(voice) = show_voice_rooms(ui, model) {
                action = Some(voice);
            }
            ui.add_space(16.0);
        });
    action
}

/// "Salas de voz", right after the channels.
fn show_voice_rooms(ui: &mut Ui, model: &ShellModel<'_>) -> Option<ShellAction> {
    let rooms = model
        .rooms
        .filter(|rooms| voice_rooms::section_visible(rooms))?;
    let lives = Lives {
        broadcasts: model.broadcasts,
        watching: model.watching,
    };
    voice_rooms::show_section(ui, rooms, &lives).map(ShellAction::Voice)
}

/// `.desk-sidebar-hint`, left-aligned.
fn paint_hint(ui: &Ui, top_left: egui::Pos2, width: f32) -> f32 {
    let galley = ui.painter().layout(
        "Nenhum canal com transmissão por aqui.".to_owned(),
        theme::font(13.0, Weight::Regular),
        theme::TEXT_DIM,
        width,
    );
    let height = galley.size().y;
    ui.painter().galley(top_left, galley, theme::TEXT_DIM);
    height
}

fn channel_entry(ui: &mut Ui, channel: &Channel, model: &ShellModel<'_>) -> Option<ShellAction> {
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    let color = if channel.is_mine {
        ui.painter()
            .rect_filled(row, CornerRadius::same(4), theme::BG_ACTIVE);
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    let icon = Rect::from_center_size(
        pos2(row.left() + 8.0 + 9.0, row.center().y),
        vec2(18.0, 18.0),
    );
    paint_icon(ui, Icon::Speaker, icon, color);

    let mut name_right = row.right() - 8.0;
    if channel.is_mine {
        let galley = ui.painter().layout_no_wrap(
            "VOCÊ".to_owned(),
            theme::font(10.0, Weight::Bold),
            Color32::from_rgb(0x57, 0xd3, 0x8c),
        );
        let pill = Rect::from_min_size(
            pos2(
                name_right - galley.size().x - 12.0,
                row.center().y - galley.size().y / 2.0 - 1.0,
            ),
            galley.size() + vec2(12.0, 2.0),
        );
        ui.painter().rect_filled(
            pill,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(35, 165, 90, 46),
        );
        ui.painter()
            .galley(pill.min + vec2(6.0, 1.0), galley, Color32::WHITE);
        ui.interact(
            pill,
            ui.scope_id().with(("here", &channel.channel_id)),
            Sense::hover(),
        )
        .on_hover_text("Você está neste canal");
        name_right = pill.left() - 6.0;
    }
    paint_text(
        ui,
        pos2(icon.right() + 6.0, row.center().y),
        Align2::LEFT_CENTER,
        &channel.name,
        theme::font(14.0, Weight::Regular),
        color,
        name_right - icon.right() - 6.0,
    );

    let mut action = None;
    for presenter in &channel.presenters {
        ui.add_space(2.0);
        let is_self = presenter.user_id.as_deref() == Some(model.user.id.as_str());
        let here = (channel.channel_id.as_str(), presenter.slot);
        let is_watching = model.watching == Some(here) || model.also_watching.contains(&here);
        let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
        let tip = if is_self {
            "Ver sua live (enquanto estiver aberta, ela usa sua internet)".to_owned()
        } else {
            format!("Assistir {}", presenter.name)
        };
        let response = response.on_hover_text(tip);
        let (fill, text) = if is_watching {
            (theme::BLURPLE_SOFT, theme::TEXT)
        } else if response.hovered() {
            (theme::BG_HOVER, theme::TEXT)
        } else {
            (Color32::TRANSPARENT, theme::TEXT_MUTED)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        let avatar = Rect::from_center_size(
            pos2(rect.left() + 32.0 + 11.0, rect.center().y),
            vec2(22.0, 22.0),
        );
        let seed = presenter.user_id.as_deref().unwrap_or(&presenter.name);
        paint_avatar(ui, avatar, &presenter.name, None, seed);
        let badge = paint_live_badge(
            ui,
            pos2(rect.right() - 8.0, rect.center().y),
            10.0,
            vec2(6.0, 2.0),
        );
        let name = if is_self {
            format!("{} (você)", presenter.name)
        } else {
            presenter.name.clone()
        };
        let mut name_right = rect.right() - 8.0 - badge - 8.0;
        let over_row = ui
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|pos| rect.contains(pos));
        if over_row && !is_watching && model.can_add_live {
            let plus =
                Rect::from_center_size(pos2(name_right - 12.0, rect.center().y), vec2(24.0, 24.0));
            name_right = plus.left() - 4.0;
            let id = ui
                .scope_id()
                .with(("add-live", &channel.channel_id, presenter.slot));
            if add_live_button(ui, plus, id) {
                action = Some(ShellAction::AddLive {
                    room_id: channel.channel_id.clone(),
                    slot: presenter.slot,
                });
            }
        }
        paint_text(
            ui,
            pos2(avatar.right() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            &name,
            theme::font(14.0, Weight::Regular),
            text,
            name_right - avatar.right() - 8.0,
        );
        if response.clicked() && action.is_none() {
            action = Some(ShellAction::Pick {
                room_id: channel.channel_id.clone(),
                slot: presenter.slot,
            });
        }
    }
    action
}

/// "+" on a live in the sidebar: watch it too, next to what is on screen.
fn add_live_button(ui: &mut Ui, rect: Rect, id: egui::Id) -> bool {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_text("Assistir junto (abre ao lado da live atual)")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if response.hovered() {
        theme::BG_ACTIVE
    } else {
        theme::BG_HOVER
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    let color = if response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    paint_icon(
        ui,
        Icon::Plus,
        Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
        color,
    );
    response.clicked()
}

fn voice_label(voice: &VoiceState) -> String {
    match voice {
        VoiceState::InChannel(location) => format!(
            "Em 🔊 {}",
            location.channel_name.as_deref().unwrap_or("canal de voz")
        ),
        VoiceState::NotInVoice => "Fora de canal de voz".to_owned(),
        VoiceState::Unknown => "Procurando seu canal…".to_owned(),
    }
}

/// What the user panel's leave button leaves: the live on screen first, else the
/// app's voice room you sit in. A Discord channel can only be left in Discord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeaveTarget {
    Live,
    VoiceRoom,
}

fn leave_target(watching_live: bool, place: Option<PlaceKind>) -> Option<LeaveTarget> {
    if watching_live {
        Some(LeaveTarget::Live)
    } else if place == Some(PlaceKind::VoiceRoom) {
        Some(LeaveTarget::VoiceRoom)
    } else {
        None
    }
}

/// The button's tooltip: what it does, or why there is nothing to leave.
fn leave_tip(target: Option<LeaveTarget>, place: Option<PlaceKind>) -> &'static str {
    match (target, place) {
        (Some(LeaveTarget::Live), _) => "Sair da live",
        (Some(LeaveTarget::VoiceRoom), _) => "Sair da sala de voz",
        (None, Some(PlaceKind::Discord)) => "Para sair do canal do Discord, saia pelo Discord",
        (None, _) => "Você não está em nenhuma live ou sala",
    }
}

fn leave_action(target: LeaveTarget) -> ShellAction {
    match target {
        LeaveTarget::Live => ShellAction::Leave,
        LeaveTarget::VoiceRoom => ShellAction::Voice(VoiceAction::Leave),
    }
}

fn icon_button(ui: &mut Ui, rect: Rect, icon: Icon, label: &str) -> bool {
    icon_button_enabled(ui, rect, icon, label, true)
}

fn icon_button_enabled(ui: &mut Ui, rect: Rect, icon: Icon, label: &str, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui
        .interact(rect, ui.scope_id().with(label), sense)
        .on_hover_text(label);
    let color = if !enabled {
        theme::TEXT_DIM.gamma_multiply(0.6)
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme::BG_ACTIVE);
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    paint_icon(
        ui,
        icon,
        Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
        color,
    );
    enabled && response.clicked()
}

const PAUSED_TIP: &str =
    "Sua live não gasta sua internet enquanto ninguém assiste. Volta sozinha quando alguém abrir.";

/// A live nobody watches sends nothing until someone opens it.
fn live_label(audience: Audience) -> String {
    if audience.watchers > 0 {
        format!("Ao vivo · {} assistindo", audience.watchers)
    } else if audience.video_watchers > 0 {
        "Ao vivo · só você assistindo".to_owned()
    } else {
        "Pausada: ninguém assistindo".to_owned()
    }
}

fn show_user_panel(ui: &mut Ui, rect: Rect, model: &ShellModel<'_>) -> Option<ShellAction> {
    ui.painter().rect_filled(rect, 0.0, theme::BG_PANEL);
    let inner = rect.shrink(8.0);
    let user = model.user;
    let name = user.display_name();
    let in_voice = model.transmit.is_some();

    let row = Rect::from_min_size(inner.min, vec2(inner.width(), 32.0));
    let avatar = Rect::from_min_size(row.min, vec2(32.0, 32.0));
    paint_avatar(ui, avatar, name, user.avatar_url.as_deref(), &user.id);
    let dot = avatar.right_bottom() + vec2(2.0 - 5.0, 2.0 - 5.0);
    ui.painter().circle_filled(dot, 5.0 + 3.0, theme::BG_PANEL);
    ui.painter().circle_filled(
        dot,
        5.0,
        if in_voice {
            theme::GREEN
        } else {
            theme::TEXT_DIM
        },
    );

    let mut action = None;
    let picture = ui
        .interact(avatar, ui.scope_id().with("account"), Sense::click())
        .on_hover_text("Sua conta")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if picture.clicked() {
        account_menu::toggle(ui.ctx());
    }
    if account_menu::show(ui.ctx(), avatar, user) {
        action = Some(ShellAction::Logout);
    }

    let leave = Rect::from_min_size(pos2(row.right() - 32.0, row.top()), vec2(32.0, 32.0));
    let phone = leave.translate(vec2(-32.0 - 8.0, 0.0));
    if icon_button(ui, phone, Icon::Phone, "Conectar celular") {
        action = Some(ShellAction::ConnectPhone);
    }
    let place_kind = model.place.map(|place| place.kind);
    let target = leave_target(model.watched_name.is_some(), place_kind);
    let tip = leave_tip(target, place_kind);
    if icon_button_enabled(ui, leave, Icon::Leave, tip, target.is_some())
        && let Some(target) = target
    {
        action = Some(leave_action(target));
    }

    let text_left = avatar.right() + 8.0;
    let text_width = phone.left() - 8.0 - text_left;
    paint_text(
        ui,
        pos2(text_left, row.top() + 1.0),
        Align2::LEFT_TOP,
        name,
        theme::font(14.0, Weight::Bold),
        theme::TEXT,
        text_width,
    );
    let status = match (model.audience.filter(|_| model.is_live), model.transmit) {
        (Some(audience), _) => live_label(audience),
        (None, Some(place)) => format!("Em 🔊 {}", place.name),
        (None, None) => voice_label(model.voice),
    };
    let status_rect = paint_text(
        ui,
        pos2(text_left, row.bottom() - 1.0),
        Align2::LEFT_BOTTOM,
        &status,
        theme::font(12.0, Weight::Regular),
        theme::TEXT_DIM,
        text_width,
    );

    if model
        .audience
        .is_some_and(|a| model.is_live && a.watchers == 0 && a.video_watchers == 0)
    {
        ui.interact(
            status_rect,
            ui.scope_id().with("live-status"),
            Sense::hover(),
        )
        .on_hover_text(PAUSED_TIP);
    }

    let transmit = Rect::from_min_size(
        pos2(inner.left(), row.bottom() + 8.0),
        vec2(inner.width(), 36.0),
    );
    let enabled = in_voice || model.is_live;
    let label = if model.is_live {
        "Encerrar transmissão"
    } else {
        "Transmitir"
    };
    let tip = if enabled {
        label
    } else {
        "Entre em uma sala ou canal de voz para transmitir"
    };
    let response = ui
        .interact(transmit, ui.scope_id().with("transmit"), Sense::click())
        .on_hover_text(tip);
    let (fill, color) = match (enabled, model.is_live, response.hovered()) {
        (false, _, _) => (theme::BG_RAISED, theme::TEXT_DIM),
        (true, true, true) => (theme::RED_ACTIVE, Color32::WHITE),
        (true, true, false) => (theme::RED, Color32::WHITE),
        (true, false, true) => (theme::BLURPLE_HOVER, Color32::WHITE),
        (true, false, false) => (theme::BLURPLE, Color32::WHITE),
    };
    ui.painter()
        .rect_filled(transmit, CornerRadius::same(4), fill);
    let label =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::font(14.0, Weight::Semibold), color);
    let content = 20.0 + 8.0 + label.size().x;
    let left = transmit.center().x - content / 2.0;
    paint_icon(
        ui,
        Icon::Screen,
        Rect::from_center_size(pos2(left + 10.0, transmit.center().y), vec2(20.0, 20.0)),
        color,
    );
    ui.painter().galley(
        pos2(left + 28.0, transmit.center().y - label.size().y / 2.0),
        label,
        color,
    );
    if enabled && response.clicked() {
        action = Some(ShellAction::Transmit);
    }
    action
}

// --- Main area ---

/// `.desk-stage`'s padding around the player.
const STAGE_PADDING: f32 = 16.0;

fn show_main(
    ui: &mut Ui,
    rect: Rect,
    model: &ShellModel<'_>,
) -> (Option<ShellAction>, Option<Rect>) {
    ui.painter().rect_filled(rect, 0.0, theme::BG_MAIN);
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_HEIGHT));
    let stage = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
    if model.compress_open {
        compress_header(ui, head);
        paint_header_shadow(ui, head);
        return (None, Some(stage));
    }
    let mut leave = None;
    match model.place {
        None => {
            ui.painter().text(
                pos2(head.left() + 16.0, head.center().y),
                Align2::LEFT_CENTER,
                APP_NAME,
                theme::font(15.0, Weight::Bold),
                theme::TEXT,
            );
        }
        Some(place) => {
            let icon = if place.kind == PlaceKind::Lobby {
                Icon::Screen
            } else {
                Icon::Speaker
            };
            let glyph = Rect::from_center_size(
                pos2(head.left() + 16.0 + 11.0, head.center().y),
                vec2(22.0, 22.0),
            );
            paint_icon(ui, icon, glyph, theme::TEXT_DIM);
            let right = match model.watched_name {
                Some(name) => {
                    let (clicked, left_edge) = watching_parts(ui, head, name);
                    if clicked {
                        leave = Some(ShellAction::Leave);
                    }
                    left_edge
                }
                None => head.right() - 16.0,
            };
            let title = paint_text(
                ui,
                pos2(glyph.right() + 8.0, head.center().y),
                Align2::LEFT_CENTER,
                &place.name,
                theme::font(15.0, Weight::Bold),
                theme::TEXT,
                right - glyph.right() - 8.0,
            );
            if let Some(name) = model.watched_name {
                watching_label(ui, head, title.right(), right, name);
            }
        }
    }
    paint_header_shadow(ui, head);

    if let Some((title, text)) = overlay_text(model) {
        empty_state(ui, stage, title, text);
        return (leave, None);
    }
    let player = model.place.map(|_| stage.shrink(STAGE_PADDING));
    (leave, player)
}

/// "Compactar vídeo" and what it is for, like a channel's name and topic.
fn compress_header(ui: &Ui, head: Rect) {
    let glyph = Rect::from_center_size(
        pos2(head.left() + 16.0 + 11.0, head.center().y),
        vec2(22.0, 22.0),
    );
    paint_icon(ui, Icon::Compress, glyph, theme::TEXT_DIM);
    let title = paint_text(
        ui,
        pos2(glyph.right() + 8.0, head.center().y),
        Align2::LEFT_CENTER,
        "Compactar vídeo",
        theme::font(15.0, Weight::Bold),
        theme::TEXT,
        head.right() - 16.0 - glyph.right() - 8.0,
    );
    let divider_x = title.right() + 8.0 + 4.0;
    if divider_x + 16.0 > head.right() - 16.0 {
        return;
    }
    ui.painter().rect_filled(
        Rect::from_center_size(pos2(divider_x, head.center().y), vec2(1.0, 22.0)),
        0.0,
        theme::BG_ACTIVE,
    );
    paint_text(
        ui,
        pos2(divider_x + 4.0 + 8.0, head.center().y),
        Align2::LEFT_CENTER,
        "deixa qualquer vídeo com até 20 MB para mandar no Discord",
        theme::font(14.0, Weight::Regular),
        theme::TEXT_MUTED,
        head.right() - 16.0 - divider_x - 12.0,
    );
}

/// The header's right end while watching: the AO VIVO badge and "Sair da live".
/// Returns whether that was clicked, and where the parts begin.
fn watching_parts(ui: &mut Ui, head: Rect, _name: &str) -> (bool, f32) {
    const HEIGHT: f32 = 28.0;
    let label = ui.painter().layout_no_wrap(
        "Sair da live".to_owned(),
        theme::font(13.0, Weight::Semibold),
        theme::TEXT,
    );
    let width = 10.0 + 16.0 + 6.0 + label.size().x + 10.0;
    let button = Rect::from_min_size(
        pos2(head.right() - 16.0 - width, head.center().y - HEIGHT / 2.0),
        vec2(width, HEIGHT),
    );
    let response = ui
        .interact(button, ui.scope_id().with("leave-live"), Sense::click())
        .on_hover_text("Parar de assistir esta live")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if response.is_pointer_button_down_on() {
        theme::RED_ACTIVE
    } else if response.hovered() {
        theme::RED
    } else {
        theme::BG_RAISED
    };
    ui.painter()
        .rect_filled(button, CornerRadius::same(4), fill);
    paint_icon(
        ui,
        Icon::Leave,
        Rect::from_min_size(
            pos2(button.left() + 10.0, button.center().y - 8.0),
            vec2(16.0, 16.0),
        ),
        theme::TEXT,
    );
    ui.painter().galley(
        pos2(
            button.left() + 32.0,
            button.center().y - label.size().y / 2.0,
        ),
        label,
        theme::TEXT,
    );
    // `.desk-main-live`: as tall as the button beside it.
    let badge_width = paint_live_badge(
        ui,
        pos2(button.left() - 8.0, head.center().y),
        12.0,
        vec2(10.0, 7.0),
    );
    (response.clicked(), button.left() - 8.0 - badge_width - 8.0)
}

/// The divider and "assistindo …" after the place's name.
fn watching_label(ui: &Ui, head: Rect, after: f32, before: f32, name: &str) {
    let divider_x = after + 8.0 + 4.0;
    if divider_x + 16.0 > before {
        return;
    }
    ui.painter().rect_filled(
        Rect::from_center_size(pos2(divider_x, head.center().y), vec2(1.0, 22.0)),
        0.0,
        theme::BG_ACTIVE,
    );
    paint_text(
        ui,
        pos2(divider_x + 4.0 + 8.0, head.center().y),
        Align2::LEFT_CENTER,
        &format!("assistindo {name}"),
        theme::font(14.0, Weight::Regular),
        theme::TEXT_MUTED,
        before - divider_x - 12.0,
    );
}

/// What the stage says when there is no player to show (`renderOverlay`).
fn overlay_text(model: &ShellModel<'_>) -> Option<(&'static str, &'static str)> {
    match model.place {
        Some(place) if place.kind == PlaceKind::Lobby && model.watching.is_none() => Some((
            "Você não está em nenhuma call",
            "Como admin, você pode abrir qualquer live ativa pela barra lateral.",
        )),
        Some(_) => None,
        None => match model.voice {
            VoiceState::NotInVoice => Some((
                "Você não está em um canal de voz",
                "Entre em uma sala de voz aqui ou em um canal de voz de um servidor onde o bot está para ver e transmitir lives.",
            )),
            VoiceState::Unknown => Some((
                "Procurando seu canal de voz…",
                "Isso leva só alguns segundos.",
            )),
            VoiceState::InChannel(_) => None,
        },
    }
}

/// `.desk-empty`: the big speaker, a title and a line of help, centred.
fn empty_state(ui: &Ui, stage: Rect, title: &str, text: &str) {
    const WIDTH: f32 = 360.0;
    let width = WIDTH.min(stage.width() - 32.0);
    let text_galley_height = {
        let galley = ui.painter().layout(
            text.to_owned(),
            theme::font(14.0, Weight::Regular),
            theme::TEXT_MUTED,
            width,
        );
        galley.size().y * 1.45 / 1.3
    };
    let total = 88.0 + 20.0 + 24.0 + 8.0 + text_galley_height;
    let top = stage.center().y - total / 2.0;

    let art = Rect::from_center_size(pos2(stage.center().x, top + 44.0), vec2(88.0, 88.0));
    ui.painter()
        .rect_filled(art, CornerRadius::same(28), theme::BG_SIDEBAR);
    paint_icon(
        ui,
        Icon::Speaker,
        Rect::from_center_size(art.center(), vec2(40.0, 40.0)),
        theme::TEXT_DIM,
    );

    let title_top = art.bottom() + 20.0;
    ui.painter().text(
        pos2(stage.center().x, title_top),
        Align2::CENTER_TOP,
        title,
        theme::font(18.0, Weight::Bold),
        theme::TEXT,
    );
    paint_paragraph(
        ui,
        pos2(stage.center().x, title_top + 24.0 + 8.0),
        text,
        theme::font(14.0, Weight::Regular),
        theme::TEXT_MUTED,
        width,
        20.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_a_live_on_screen_comes_first() {
        let target = leave_target(true, Some(PlaceKind::VoiceRoom));
        assert_eq!(target, Some(LeaveTarget::Live));
        assert!(matches!(
            leave_action(LeaveTarget::Live),
            ShellAction::Leave
        ));
        assert_eq!(
            leave_tip(target, Some(PlaceKind::VoiceRoom)),
            "Sair da live"
        );
    }

    #[test]
    fn otherwise_it_leaves_the_voice_room() {
        let target = leave_target(false, Some(PlaceKind::VoiceRoom));
        assert_eq!(target, Some(LeaveTarget::VoiceRoom));
        assert!(matches!(
            leave_action(LeaveTarget::VoiceRoom),
            ShellAction::Voice(VoiceAction::Leave)
        ));
        assert_eq!(
            leave_tip(target, Some(PlaceKind::VoiceRoom)),
            "Sair da sala de voz"
        );
    }

    #[test]
    fn a_discord_channel_or_nowhere_has_nothing_to_leave_here() {
        assert_eq!(leave_target(false, Some(PlaceKind::Discord)), None);
        assert_eq!(leave_target(false, Some(PlaceKind::Lobby)), None);
        assert_eq!(leave_target(false, None), None);
        assert_eq!(
            leave_tip(None, Some(PlaceKind::Discord)),
            "Para sair do canal do Discord, saia pelo Discord"
        );
        assert_eq!(
            leave_tip(None, None),
            "Você não está em nenhuma live ou sala"
        );
    }
}
