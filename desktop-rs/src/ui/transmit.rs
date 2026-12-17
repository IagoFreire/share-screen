//! "Transmitir" (transmitModal.ts): what to share on the left, quality and sound on the
//! right, one button to go live.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui,
    pos2, vec2,
};

use super::dialog::{self, ButtonKind};
use super::theme::{self, Weight};
use super::transmit_settings;
use super::widgets::{Icon, paint_icon, paint_text};
use crate::broadcast::audio::{self, AudioApp};
use crate::broadcast::capture::Target;
use crate::broadcast::choice::Choice;
use crate::broadcast::live::AudioSource;
use crate::broadcast::quality::{AudioQuality, Preset};
use crate::broadcast::snapshot::Image;
use crate::broadcast::sources::{self, Source, SourceKind};

/// How often the app list (and its meters) refreshes while the dialog is open.
const APPS_POLL: Duration = Duration::from_millis(1500);
const MODAL_WIDTH: f32 = 880.0;
const SETTINGS_MIN_WIDTH: f32 = 260.0;
const GRID_PADDING: egui::Vec2 = egui::Vec2::new(20.0, 16.0);
const TILE_MIN_WIDTH: f32 = 150.0;
const TILE_GAP: f32 = 12.0;
const TILE_LABEL_HEIGHT: f32 = 30.0;
const GRID_MIN_HEIGHT: f32 = 180.0;
const GRID_MAX_SHARE: f32 = 0.46;
const TABS_HEIGHT: f32 = 39.0;

/// The per-app sound list, as far as the helper has answered.
pub enum Apps {
    Searching,
    Listed(Vec<AudioApp>),
    /// No helper, or it failed: the choice per app is not available on this PC.
    Unavailable,
}

struct Tile {
    target: Target,
    kind: SourceKind,
    name: String,
    thumbnail: Option<TextureHandle>,
    icon: Option<TextureHandle>,
}

/// What the dialog asks of the app.
pub enum TransmitAction {
    Close,
    GoLive {
        target: Target,
        quality: Preset,
        /// None: the live goes without sound.
        audio: Option<(AudioQuality, AudioSource)>,
    },
}

pub struct TransmitDialog {
    pub channel_name: String,
    pub choice: Choice,
    settings_path: PathBuf,
    tiles: Option<Vec<Tile>>,
    sources: Option<Receiver<Vec<Source>>>,
    tab: SourceKind,
    selected: Option<Target>,
    pub apps: Apps,
    helper: Option<PathBuf>,
    apps_answer: Option<Receiver<Option<Vec<AudioApp>>>>,
    last_poll: Option<Instant>,
    /// Entering live; everything waits.
    pub busy: bool,
    pub error: String,
    /// The settings column's content height, from the last frame.
    pub settings_height: f32,
}

impl TransmitDialog {
    pub fn open(channel_name: String, settings_path: PathBuf) -> Self {
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let _ = sender.send(sources::list());
        });
        let helper = audio::helper_path();
        Self {
            channel_name,
            choice: Choice::load(&settings_path),
            settings_path,
            tiles: None,
            sources: Some(receiver),
            tab: SourceKind::Screen,
            selected: None,
            apps: if helper.is_some() {
                Apps::Searching
            } else {
                Apps::Unavailable
            },
            helper,
            apps_answer: None,
            last_poll: None,
            busy: false,
            error: String::new(),
            settings_height: 420.0,
        }
    }

    pub fn save_choice(&self) {
        self.choice.save(&self.settings_path);
    }

    /// Takes what the background work found since the last frame.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(found) = self.sources.as_ref().and_then(|r| r.try_recv().ok()) {
            self.sources = None;
            self.selected = found
                .iter()
                .find(|source| source.kind == SourceKind::Screen)
                .map(|source| source.target);
            self.tiles = Some(found.into_iter().map(|source| tile(ctx, source)).collect());
        }
        if let Some(answer) = self.apps_answer.as_ref().and_then(|r| r.try_recv().ok()) {
            self.apps_answer = None;
            self.apps = match answer {
                Some(apps) => Apps::Listed(apps),
                None => Apps::Unavailable,
            };
        }
        let due = self.last_poll.is_none_or(|at| at.elapsed() >= APPS_POLL);
        let polling = !matches!(self.apps, Apps::Unavailable) && self.apps_answer.is_none();
        if let (true, true, Some(helper)) = (due, polling, self.helper.clone()) {
            self.last_poll = Some(Instant::now());
            let (sender, receiver) = channel();
            std::thread::spawn(move || {
                let _ = sender.send(audio::list_apps(&helper).ok());
            });
            self.apps_answer = Some(receiver);
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    pub fn show(&mut self, ctx: &egui::Context, area: Rect) -> Option<TransmitAction> {
        self.poll(ctx);
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let (action, backdrop_clicked) =
            dialog::show_modal(ctx, "transmit", area, |ui| self.paint(ui, area));
        if !self.busy && (escape || backdrop_clicked) {
            return Some(TransmitAction::Close);
        }
        action
    }

    fn paint(&mut self, ui: &mut Ui, area: Rect) -> Option<TransmitAction> {
        let room = area.shrink(dialog::BACKDROP_PADDING);
        let width = MODAL_WIDTH.min(room.width());
        let settings_width = SETTINGS_MIN_WIDTH.max(width / 2.4);
        let sources_width = width - settings_width;
        let title = format!("Transmitir em 🔊 {}", self.channel_name);
        let sub = "Escolha o que o pessoal vai ver";
        let head = head_height(ui, sources_width, &title, sub);
        let grid = self.grid_height(sources_width, area.height());
        let body = (head + TABS_HEIGHT + grid)
            .max(self.settings_height)
            .min(room.height() - dialog::FOOT_HEIGHT);
        let rect = Rect::from_center_size(room.center(), vec2(width, body + dialog::FOOT_HEIGHT));
        dialog::paint_box(ui, rect);
        dialog::claim(ui, rect, "transmit");

        let sources_rect = Rect::from_min_size(rect.min, vec2(sources_width, body));
        dialog::paint_head(ui, sources_rect.min, sources_width, &title, sub);
        let tabs = Rect::from_min_size(
            pos2(sources_rect.left(), sources_rect.top() + head),
            vec2(sources_width, TABS_HEIGHT),
        );
        self.paint_tabs(ui, tabs);
        let grid_rect = Rect::from_min_max(pos2(tabs.left(), tabs.bottom()), sources_rect.max);
        self.paint_grid(ui, grid_rect);
        ui.painter().line_segment(
            [
                pos2(sources_rect.right() - 0.5, sources_rect.top()),
                pos2(sources_rect.right() - 0.5, sources_rect.bottom()),
            ],
            Stroke::new(1.0, theme::BG_RAISED),
        );

        let settings_rect = Rect::from_min_max(
            pos2(sources_rect.right(), rect.top()),
            pos2(rect.right(), rect.top() + body),
        );
        self.settings_height = transmit_settings::show(ui, settings_rect, self);
        self.paint_foot(ui, rect)
    }

    fn visible_count(&self) -> usize {
        self.tiles.as_ref().map_or(0, |tiles| {
            tiles.iter().filter(|tile| tile.kind == self.tab).count()
        })
    }

    fn columns(inner_width: f32) -> (usize, f32) {
        let columns =
            (((inner_width + TILE_GAP) / (TILE_MIN_WIDTH + TILE_GAP)).floor() as usize).max(1);
        let tile_width = (inner_width - TILE_GAP * (columns - 1) as f32) / columns as f32;
        (columns, tile_width)
    }

    fn grid_height(&self, width: f32, window_height: f32) -> f32 {
        let (columns, tile_width) = Self::columns(width - 2.0 * GRID_PADDING.x);
        let count = self.visible_count();
        let rows = count.div_ceil(columns);
        let tile_height = tile_width * 9.0 / 16.0 + TILE_LABEL_HEIGHT + 4.0;
        let content = 2.0 * GRID_PADDING.y
            + rows as f32 * tile_height
            + rows.saturating_sub(1) as f32 * TILE_GAP;
        content.clamp(
            GRID_MIN_HEIGHT,
            (window_height * GRID_MAX_SHARE).max(GRID_MIN_HEIGHT),
        )
    }

    fn paint_tabs(&mut self, ui: &Ui, rect: Rect) {
        ui.painter().line_segment(
            [
                pos2(rect.left(), rect.bottom() - 0.5),
                pos2(rect.right(), rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, theme::BG_RAISED),
        );
        let mut left = rect.left() + 20.0;
        for (kind, label) in [
            (SourceKind::Screen, "Telas"),
            (SourceKind::Window, "Janelas"),
        ] {
            let galley = ui.painter().layout_no_wrap(
                label.to_owned(),
                theme::font(14.0, Weight::Semibold),
                theme::TEXT,
            );
            let tab = Rect::from_min_size(
                pos2(left, rect.top()),
                vec2(galley.size().x, rect.height() - 1.0),
            );
            let response = ui.interact(tab, ui.scope_id().with(("tab", label)), Sense::click());
            let on = self.tab == kind;
            let color = if on || response.hovered() {
                theme::TEXT
            } else {
                theme::TEXT_MUTED
            };
            ui.painter()
                .galley(pos2(tab.left(), tab.top() + 8.0), galley, color);
            if on {
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(tab.left(), tab.bottom() - 2.0), tab.right_bottom()),
                    0.0,
                    theme::BLURPLE,
                );
            }
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked() {
                self.tab = kind;
            }
            left = tab.right() + 20.0;
        }
    }

    fn paint_grid(&mut self, ui: &mut Ui, rect: Rect) {
        let count = self.visible_count();
        if count == 0 {
            let text = if self.tiles.is_some() {
                "Nada para mostrar aqui."
            } else {
                "Carregando…"
            };
            ui.painter().text(
                pos2(rect.center().x, rect.top() + GRID_PADDING.y + 24.0),
                Align2::CENTER_TOP,
                text,
                theme::font(14.0, Weight::Regular),
                theme::TEXT_DIM,
            );
            return;
        }
        let (columns, tile_width) = Self::columns(rect.width() - 2.0 * GRID_PADDING.x);
        let tile_height = tile_width * 9.0 / 16.0 + TILE_LABEL_HEIGHT + 4.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.set_clip_rect(rect);
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("janja-sources")
            .max_height(rect.height())
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let rows = count.div_ceil(columns);
                let content = 2.0 * GRID_PADDING.y
                    + rows as f32 * tile_height
                    + rows.saturating_sub(1) as f32 * TILE_GAP;
                let (space, _) =
                    ui.allocate_exact_size(vec2(rect.width(), content), Sense::hover());
                let tiles = self
                    .tiles
                    .iter()
                    .flatten()
                    .filter(|tile| tile.kind == self.tab);
                for (index, tile) in tiles.enumerate() {
                    let (row, column) = (index / columns, index % columns);
                    let tile_rect = Rect::from_min_size(
                        pos2(
                            space.left() + GRID_PADDING.x + column as f32 * (tile_width + TILE_GAP),
                            space.top() + GRID_PADDING.y + row as f32 * (tile_height + TILE_GAP),
                        ),
                        vec2(tile_width, tile_height),
                    );
                    if paint_tile(ui, tile_rect, tile, self.selected == Some(tile.target)) {
                        picked = Some(tile.target);
                    }
                }
            });
        if picked.is_some() {
            self.selected = picked;
        }
    }

    fn paint_foot(&mut self, ui: &Ui, rect: Rect) -> Option<TransmitAction> {
        let foot = Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - dialog::FOOT_HEIGHT),
            rect.max,
        );
        let row = dialog::paint_foot(ui, foot);
        let go_label = if self.busy {
            "Entrando ao vivo…"
        } else {
            "Entrar ao vivo"
        };
        let go_width = dialog::button_width(ui, go_label);
        let go = Rect::from_min_size(
            pos2(row.right() - go_width, row.top()),
            vec2(go_width, dialog::BUTTON_HEIGHT),
        );
        let cancel_width = dialog::button_width(ui, "Cancelar");
        let cancel = Rect::from_min_size(
            pos2(go.left() - 10.0 - cancel_width, row.top()),
            vec2(cancel_width, dialog::BUTTON_HEIGHT),
        );
        if !self.error.is_empty() {
            paint_text(
                ui,
                pos2(row.left(), row.center().y),
                Align2::LEFT_CENTER,
                &self.error,
                theme::font(13.0, Weight::Regular),
                theme::ERROR,
                cancel.left() - 10.0 - row.left(),
            );
        }
        if dialog::button(ui, cancel, "Cancelar", ButtonKind::Ghost, !self.busy) {
            return Some(TransmitAction::Close);
        }
        let can_go = !self.busy && self.selected.is_some();
        if dialog::button(ui, go, go_label, ButtonKind::Primary, can_go) {
            let target = self.selected?;
            self.busy = true;
            self.error.clear();
            return Some(TransmitAction::GoLive {
                target,
                quality: self.choice.quality(),
                audio: self.audio_request(),
            });
        }
        None
    }

    /// The per-app choice where the helper answers; the whole computer's sound where it
    /// doesn't (today's "system" mode).
    fn audio_request(&self) -> Option<(AudioQuality, AudioSource)> {
        if !self.choice.audio {
            return None;
        }
        let source = match (&self.apps, &self.helper) {
            (Apps::Unavailable, _) | (_, None) => AudioSource::System,
            (_, Some(helper)) => AudioSource::Apps {
                helper: helper.clone(),
                exclude: self.choice.excluded_apps.iter().cloned().collect(),
            },
        };
        Some((self.choice.effective_audio_quality(), source))
    }
}

fn head_height(ui: &Ui, width: f32, title: &str, sub: &str) -> f32 {
    let text_width = width - 2.0 * dialog::HEAD_PADDING_X;
    let title = ui.painter().layout(
        title.to_owned(),
        theme::font(18.0, Weight::Bold),
        theme::TEXT,
        text_width,
    );
    let sub = dialog::wrapped(ui, sub, 14.0, theme::TEXT_MUTED, text_width, 20.0);
    18.0 + title.size().y + 4.0 + sub.size().y + 12.0
}

fn texture(ctx: &egui::Context, name: &str, image: &Image) -> TextureHandle {
    let color = egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.rgba);
    ctx.load_texture(name, color, TextureOptions::LINEAR)
}

fn tile(ctx: &egui::Context, source: Source) -> Tile {
    let key = format!("{:?}", source.target);
    Tile {
        thumbnail: source
            .thumbnail
            .as_ref()
            .map(|image| texture(ctx, &format!("thumb-{key}"), image)),
        icon: source
            .icon
            .as_ref()
            .map(|image| texture(ctx, &format!("icon-{key}"), image)),
        target: source.target,
        kind: source.kind,
        name: source.name,
    }
}

/// `.desk-src`: the thumbnail (cropped to 16:9), then the icon and name. True when clicked.
fn paint_tile(ui: &Ui, rect: Rect, tile: &Tile, selected: bool) -> bool {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("tile", format!("{:?}", tile.target))),
        Sense::click(),
    );
    let response = response.on_hover_text(&tile.name);
    let lift = if response.hovered() && !selected {
        -1.0
    } else {
        0.0
    };
    let rect = rect.translate(vec2(0.0, lift));
    let rounding = CornerRadius::same(8);
    ui.painter().rect_filled(rect, rounding, theme::BG_SIDEBAR);
    let inner = rect.shrink(2.0);
    let thumb = Rect::from_min_size(inner.min, vec2(inner.width(), inner.width() * 9.0 / 16.0));
    let thumb_rounding = CornerRadius {
        nw: 6,
        ne: 6,
        sw: 0,
        se: 0,
    };
    ui.painter()
        .rect_filled(thumb, thumb_rounding, Color32::from_rgb(0x11, 0x12, 0x14));
    if let Some(texture) = &tile.thumbnail {
        let uv = cover_uv(texture.resolution_vec2(), thumb.size());
        egui::Image::new(texture)
            .uv(uv)
            .corner_radius(thumb_rounding)
            .paint_at(ui, thumb);
    }
    let text_color = if selected {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let icon = Rect::from_min_size(
        pos2(inner.left() + 8.0, thumb.bottom() + 7.0),
        vec2(16.0, 16.0),
    );
    match &tile.icon {
        Some(texture) => {
            egui::Image::new(texture).paint_at(ui, icon);
        }
        None => paint_icon(ui, Icon::Screen, icon, text_color),
    }
    paint_text(
        ui,
        pos2(icon.right() + 6.0, icon.center().y),
        Align2::LEFT_CENTER,
        &tile.name,
        theme::font(12.0, Weight::Semibold),
        text_color,
        inner.right() - 8.0 - icon.right() - 6.0,
    );
    let border = if selected {
        theme::BLURPLE
    } else if response.hovered() {
        theme::BG_ACTIVE
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_stroke(
        rect,
        rounding,
        Stroke::new(2.0, border),
        egui::StrokeKind::Inside,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

/// `object-fit: cover`: the part of the picture that fills `frame` without stretching.
fn cover_uv(picture: egui::Vec2, frame: egui::Vec2) -> Rect {
    let picture_aspect = picture.x / picture.y.max(1.0);
    let frame_aspect = frame.x / frame.y.max(1.0);
    if picture_aspect > frame_aspect {
        let share = frame_aspect / picture_aspect;
        Rect::from_min_max(
            pos2((1.0 - share) / 2.0, 0.0),
            pos2((1.0 + share) / 2.0, 1.0),
        )
    } else {
        let share = picture_aspect / frame_aspect;
        Rect::from_min_max(
            pos2(0.0, (1.0 - share) / 2.0),
            pos2(1.0, (1.0 + share) / 2.0),
        )
    }
}
