//! "Compactar vídeo": pick (or drop) a video, see how big it is, how big it will be and
//! how much quality it has to give up to fit Discord's 20 MB, then squeeze it.

use std::path::Path;

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::compress_text::{describe, duration, file_name, megabytes, percent, thousands};
use super::dialog::{self, ButtonKind};
use super::theme::{self, Weight};
use super::widgets::{Icon, paint_icon, paint_text};
use crate::compress::format::Format;
use crate::compress::plan::{self, LIMIT_BYTES, Source, Verdict};
use crate::compress::{self, Compressor, State};

const MAX_WIDTH: f32 = 620.0;
const SIDE_PADDING: f32 = 32.0;
const CARD_PADDING: f32 = 20.0;
const DROP_HEIGHT: f32 = 220.0;
const FILE_HEIGHT: f32 = 76.0;
const PREVIEW_HEIGHT: f32 = 252.0;
const GAP: f32 = 16.0;
/// Under this much lost, the percentage is green; from the second, red.
const LIGHT_CUT: f64 = 0.5;
const HEAVY_CUT: f64 = 0.8;

/// The page, under the header.
pub fn show(ui: &mut Ui, rect: Rect, compressor: &Compressor) {
    let state = compressor.state();
    take_drops(ui, compressor, &state);
    let mut page = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    egui::ScrollArea::vertical()
        .id_salt("compress-page")
        .show(&mut page, |ui| {
            ui.set_width(rect.width());
            let width = (rect.width() - 2.0 * SIDE_PADDING).min(MAX_WIDTH);
            let column = Column {
                left: rect.center().x - width / 2.0,
                width,
            };
            ui.add_space(32.0);
            intro(ui, &column);
            ui.add_space(24.0);
            file_section(ui, &column, &state, compressor);
            if let Some((source, outcome)) = preview_of(&state) {
                ui.add_space(GAP);
                preview(ui, &column, &source, outcome);
            }
            if can_pick_format(&state) {
                ui.add_space(GAP);
                format_picker(ui, &column, compressor);
            }
            ui.add_space(GAP);
            actions(ui, &column, &state, compressor);
            ui.add_space(32.0);
        });
}

/// A video dropped anywhere on the page.
fn take_drops(ui: &Ui, compressor: &Compressor, state: &State) {
    let dropped = ui.input(|input| {
        input
            .raw
            .dropped_files
            .iter()
            .map(|file| file.path().to_path_buf())
            .find(|path| !path.as_os_str().is_empty())
    });
    if let Some(path) = dropped
        && !state.is_busy()
    {
        compressor.open(path);
    }
}

struct Column {
    left: f32,
    width: f32,
}

impl Column {
    /// The next `height` of the page, as wide as the column.
    fn row(&self, ui: &mut Ui, height: f32) -> Rect {
        let (full, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        Rect::from_min_size(pos2(self.left, full.top()), vec2(self.width, height))
    }
}

fn intro(ui: &mut Ui, column: &Column) {
    let title = ui.painter().layout(
        "Mande vídeos grandes no Discord".to_owned(),
        theme::font(20.0, Weight::Bold),
        theme::TEXT,
        column.width,
    );
    let text = dialog::wrapped(
        ui,
        "A Janja baixa a qualidade só o necessário para o vídeo caber em 20 MB. O original \
         fica intacto: a cópia compactada sai no formato que você escolher, na mesma pasta.",
        14.0,
        theme::TEXT_MUTED,
        column.width,
        20.0,
    );
    let height = title.size().y + 6.0 + text.size().y;
    let rect = column.row(ui, height);
    let text_top = rect.top() + title.size().y + 6.0;
    ui.painter().galley(rect.min, title, theme::TEXT);
    ui.painter()
        .galley(pos2(rect.left(), text_top), text, theme::TEXT_MUTED);
}

// --- The file ---

fn file_section(ui: &mut Ui, column: &Column, state: &State, compressor: &Compressor) {
    let (path, line, line_color) = match state {
        State::Empty => {
            drop_zone(ui, column, compressor);
            return;
        }
        State::Reading { path } => (path, "Lendo o vídeo…".to_owned(), theme::TEXT_DIM),
        State::Unreadable { path, message } => (path, message.clone(), theme::ERROR),
        State::Chosen { path, source, .. }
        | State::Working { path, source, .. }
        | State::Done { path, source, .. }
        | State::Failed { path, source, .. } => (path, describe(source), theme::TEXT_DIM),
    };
    let rect = column.row(ui, FILE_HEIGHT);
    card(ui, rect);
    let badge = Rect::from_min_size(
        pos2(rect.left() + 16.0, rect.center().y - 22.0),
        vec2(44.0, 44.0),
    );
    ui.painter()
        .rect_filled(badge, CornerRadius::same(8), theme::BG_RAISED);
    paint_icon(
        ui,
        Icon::Video,
        Rect::from_center_size(badge.center(), vec2(24.0, 24.0)),
        theme::BLURPLE,
    );
    let label = "Trocar vídeo";
    let button_width = dialog::button_width(ui, label);
    let button = Rect::from_min_size(
        pos2(
            rect.right() - 16.0 - button_width,
            rect.center().y - dialog::BUTTON_HEIGHT / 2.0,
        ),
        vec2(button_width, dialog::BUTTON_HEIGHT),
    );
    if secondary_button(ui, button, label, !state.is_busy()) {
        compressor.choose();
    }
    let text_left = badge.right() + 14.0;
    let text_width = button.left() - 16.0 - text_left;
    paint_text(
        ui,
        pos2(text_left, rect.center().y - 2.0),
        Align2::LEFT_BOTTOM,
        &file_name(path),
        theme::font(15.0, Weight::Semibold),
        theme::TEXT,
        text_width,
    );
    paint_text(
        ui,
        pos2(text_left, rect.center().y + 2.0),
        Align2::LEFT_TOP,
        &line,
        theme::font(13.0, Weight::Regular),
        line_color,
        text_width,
    );
}

/// Nothing chosen: a big target to click or drop a video on.
fn drop_zone(ui: &mut Ui, column: &Column, compressor: &Compressor) {
    let rect = column.row(ui, DROP_HEIGHT);
    let response = ui
        .interact(rect, ui.scope_id().with("drop-zone"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let dragging = ui.input(|input| !input.raw.hovered_files.is_empty());
    let (fill, stroke) = if dragging {
        (theme::BLURPLE_SOFT, Stroke::new(2.0, theme::BLURPLE))
    } else if response.hovered() {
        (theme::BG_HOVER, Stroke::new(1.0, theme::BLURPLE))
    } else {
        (theme::BG_SIDEBAR, Stroke::new(1.0, theme::BG_ACTIVE))
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), theme::BG_SIDEBAR);
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        stroke,
        egui::StrokeKind::Inside,
    );

    let art = Rect::from_center_size(pos2(rect.center().x, rect.top() + 56.0), vec2(64.0, 64.0));
    ui.painter()
        .rect_filled(art, CornerRadius::same(20), theme::BG_RAISED);
    paint_icon(
        ui,
        Icon::Video,
        Rect::from_center_size(art.center(), vec2(32.0, 32.0)),
        if dragging {
            theme::BLURPLE
        } else {
            theme::TEXT_DIM
        },
    );
    let title = if dragging {
        "Solte para escolher este vídeo"
    } else {
        "Arraste um vídeo para cá"
    };
    ui.painter().text(
        pos2(rect.center().x, art.bottom() + 16.0),
        Align2::CENTER_TOP,
        title,
        theme::font(16.0, Weight::Semibold),
        theme::TEXT,
    );
    ui.painter().text(
        pos2(rect.center().x, art.bottom() + 42.0),
        Align2::CENTER_TOP,
        "ou clique para escolher · MP4, MOV, MKV, AVI, WMV, WEBM…",
        theme::font(13.0, Weight::Regular),
        theme::TEXT_DIM,
    );
    let label = "Escolher vídeo";
    let width = dialog::button_width(ui, label);
    let button = Rect::from_center_size(
        pos2(
            rect.center().x,
            rect.bottom() - 24.0 - dialog::BUTTON_HEIGHT / 2.0,
        ),
        vec2(width, dialog::BUTTON_HEIGHT),
    );
    let pressed = dialog::button(ui, button, label, ButtonKind::Primary, true);
    if pressed || response.clicked() {
        compressor.choose();
    }
}

// --- The preview ---

/// What the right side of the preview says.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Outcome {
    Planned(plan::Plan),
    Made(u64),
    Fits,
}

fn preview_of(state: &State) -> Option<(Source, Outcome)> {
    let from_verdict = |verdict: &Verdict| match *verdict {
        Verdict::Fits => Outcome::Fits,
        Verdict::Squeeze(plan) => Outcome::Planned(plan),
    };
    match state {
        State::Chosen {
            source, verdict, ..
        }
        | State::Failed {
            source, verdict, ..
        } => Some((*source, from_verdict(verdict))),
        State::Working { source, plan, .. } => Some((*source, Outcome::Planned(*plan))),
        State::Done { source, bytes, .. } => Some((*source, Outcome::Made(*bytes))),
        State::Empty | State::Reading { .. } | State::Unreadable { .. } => None,
    }
}

/// The words and colors for one outcome.
struct Telling {
    after_label: &'static str,
    after_value: String,
    after_color: Color32,
    /// How much of the bar stays, 0 to 1.
    kept: f32,
    bar_color: Color32,
    caption: String,
    big: String,
    big_color: Color32,
    title: String,
    detail: String,
}

fn tell(source: &Source, outcome: Outcome) -> Telling {
    match outcome {
        Outcome::Planned(plan) if plan.expected_bytes > LIMIT_BYTES => strongest(source, &plan),
        Outcome::Planned(plan) => {
            let cut = plan::quality_cut(source, &plan);
            Telling {
                after_label: "DEPOIS DE COMPACTAR",
                after_value: format!("≈ {}", megabytes(plan.expected_bytes)),
                after_color: theme::GREEN,
                kept: (1.0 - cut) as f32,
                bar_color: theme::GREEN,
                caption: format!("{}% menor", percent(cut)),
                big: format!("−{}%", percent(cut)),
                big_color: cut_color(cut),
                title: "de qualidade a menos para caber".to_owned(),
                detail: changes(source, &plan),
            }
        }
        Outcome::Made(bytes) if bytes > LIMIT_BYTES => {
            let cut = (1.0 - bytes as f64 / source.bytes.max(1) as f64).clamp(0.0, 1.0);
            Telling {
                after_label: "FICOU COM",
                after_value: megabytes(bytes),
                after_color: theme::ERROR,
                kept: (1.0 - cut) as f32,
                bar_color: theme::ERROR,
                caption: format!("{}% menor, ainda acima do limite", percent(cut)),
                big: format!("−{}%", percent(cut)),
                big_color: cut_color(cut),
                title: "Compactação máxima, mas ainda passa de 20 MB".to_owned(),
                detail: format!(
                    "{} → {}. Corte o vídeo para mandar no Discord.",
                    megabytes(source.bytes),
                    megabytes(bytes)
                ),
            }
        }
        Outcome::Made(bytes) => {
            let cut = (1.0 - bytes as f64 / source.bytes.max(1) as f64).clamp(0.0, 1.0);
            Telling {
                after_label: "FICOU COM",
                after_value: megabytes(bytes),
                after_color: theme::GREEN,
                kept: (1.0 - cut) as f32,
                bar_color: theme::GREEN,
                caption: format!("{}% menor", percent(cut)),
                big: format!("−{}%", percent(cut)),
                big_color: cut_color(cut),
                title: "de qualidade a menos, e cabe no Discord".to_owned(),
                detail: format!("{} → {}", megabytes(source.bytes), megabytes(bytes)),
            }
        }
        Outcome::Fits => Telling {
            after_label: "DEPOIS DE COMPACTAR",
            after_value: megabytes(source.bytes),
            after_color: theme::GREEN,
            kept: 1.0,
            bar_color: theme::GREEN,
            caption: "Já está abaixo do limite".to_owned(),
            big: "0%".to_owned(),
            big_color: theme::GREEN,
            title: "Não precisa perder qualidade".to_owned(),
            detail: "Esse vídeo já cabe no Discord do jeito que está.".to_owned(),
        },
    }
}

/// A video too long for 20 MB: the strongest squeeze, and how long would fit.
fn strongest(source: &Source, plan: &plan::Plan) -> Telling {
    let cut = plan::quality_cut(source, plan);
    Telling {
        after_label: "NA COMPACTAÇÃO MÁXIMA",
        after_value: format!("≈ {}", megabytes(plan.expected_bytes)),
        after_color: theme::ERROR,
        kept: (1.0 - cut) as f32,
        bar_color: theme::ERROR,
        caption: "Ainda passa do limite".to_owned(),
        big: format!("−{}%", percent(cut)),
        big_color: cut_color(cut),
        title: "Não cabe em 20 MB: vai na compactação máxima".to_owned(),
        detail: format!(
            "{}. Para caber no Discord, corte para até {}.",
            changes(source, plan),
            duration(f64::from(plan::longest_that_fits(plan)))
        ),
    }
}

fn cut_color(cut: f64) -> Color32 {
    if cut < LIGHT_CUT {
        theme::GREEN
    } else if cut < HEAVY_CUT {
        theme::TEXT
    } else {
        theme::ERROR
    }
}

/// What changes, in a line: bitrate, picture size and frame rate.
fn changes(source: &Source, plan: &plan::Plan) -> String {
    let total = f64::from(plan.video_kbps + plan.audio_kbps);
    let bitrate = format!("{} → {} kbps", thousands(source.kbps()), thousands(total));
    let (from_w, from_h) = source.shown_size();
    let (to_w, to_h) = plan::turned(plan.width, plan.height, source.rotation);
    let size = if (to_w, to_h) == (from_w, from_h) {
        format!("{to_w}×{to_h}")
    } else {
        format!("{from_w}×{from_h} → {to_w}×{to_h}")
    };
    let source_fps = source.fps.round() as u32;
    let fps = if source_fps > plan.fps {
        format!("{source_fps} → {} fps", plan.fps)
    } else {
        format!("{} fps", plan.fps)
    };
    [bitrate, size, fps].join(" · ")
}

fn preview(ui: &mut Ui, column: &Column, source: &Source, outcome: Outcome) {
    let rect = column.row(ui, PREVIEW_HEIGHT);
    card(ui, rect);
    let inner = rect.shrink(CARD_PADDING);
    let telling = tell(source, outcome);
    let caption_y = sizes(ui, inner, source, &telling);
    quality(ui, inner, caption_y, &telling);
}

/// The two sizes and the bar under them; returns where the caption row ends.
fn sizes(ui: &Ui, inner: Rect, source: &Source, telling: &Telling) -> f32 {
    let stats = Rect::from_min_size(inner.min, vec2(inner.width(), 56.0));
    let half = (inner.width() - 48.0) / 2.0;
    stat(
        ui,
        Rect::from_min_size(stats.min, vec2(half, stats.height())),
        "TAMANHO ATUAL",
        &megabytes(source.bytes),
        theme::TEXT,
    );
    ui.painter().text(
        pos2(stats.center().x, stats.bottom() - 16.0),
        Align2::CENTER_CENTER,
        "→",
        theme::font(22.0, Weight::Regular),
        theme::TEXT_DIM,
    );
    stat(
        ui,
        Rect::from_min_size(
            pos2(stats.right() - half, stats.top()),
            vec2(half, stats.height()),
        ),
        telling.after_label,
        &telling.after_value,
        telling.after_color,
    );

    // The whole file, and the part that stays.
    let bar = Rect::from_min_size(
        pos2(inner.left(), stats.bottom() + 16.0),
        vec2(inner.width(), 10.0),
    );
    ui.painter()
        .rect_filled(bar, CornerRadius::same(5), theme::BG_ACTIVE);
    let kept = Rect::from_min_size(
        bar.min,
        vec2(
            (bar.width() * telling.kept.clamp(0.0, 1.0)).max(10.0),
            bar.height(),
        ),
    );
    ui.painter()
        .rect_filled(kept, CornerRadius::same(5), telling.bar_color);
    let caption_y = bar.bottom() + 8.0;
    ui.painter().text(
        pos2(inner.left(), caption_y),
        Align2::LEFT_TOP,
        "Limite do Discord: 20 MB",
        theme::font(12.0, Weight::Regular),
        theme::TEXT_DIM,
    );
    ui.painter().text(
        pos2(inner.right(), caption_y),
        Align2::RIGHT_TOP,
        &telling.caption,
        theme::font(12.0, Weight::Regular),
        theme::TEXT_DIM,
    );
    caption_y + 16.0
}

/// How much quality goes: the big percentage and what changes.
fn quality(ui: &Ui, inner: Rect, top: f32, telling: &Telling) {
    let divider_y = top + 18.0;
    ui.painter().rect_filled(
        Rect::from_min_size(pos2(inner.left(), divider_y), vec2(inner.width(), 1.0)),
        0.0,
        theme::BG_ACTIVE,
    );
    let area = Rect::from_min_max(pos2(inner.left(), divider_y + 1.0), inner.max);
    let big = paint_text(
        ui,
        pos2(area.left(), area.center().y),
        Align2::LEFT_CENTER,
        &telling.big,
        theme::font(34.0, Weight::Bold),
        telling.big_color,
        140.0,
    );
    let text_left = big.right().max(area.left() + 96.0) + 16.0;
    let text_width = area.right() - text_left;
    paint_text(
        ui,
        pos2(text_left, area.center().y - 1.0),
        Align2::LEFT_BOTTOM,
        &telling.title,
        theme::font(15.0, Weight::Semibold),
        theme::TEXT,
        text_width,
    );
    let detail = dialog::wrapped(
        ui,
        &telling.detail,
        13.0,
        theme::TEXT_MUTED,
        text_width,
        18.0,
    );
    ui.painter().galley(
        pos2(text_left, area.center().y + 3.0),
        detail,
        theme::TEXT_MUTED,
    );
}

/// A small caps label over a big number.
fn stat(ui: &Ui, rect: Rect, label: &str, value: &str, color: Color32) {
    paint_text(
        ui,
        rect.min,
        Align2::LEFT_TOP,
        label,
        theme::font(11.0, Weight::Bold),
        theme::TEXT_DIM,
        rect.width(),
    );
    paint_text(
        ui,
        pos2(rect.left(), rect.bottom()),
        Align2::LEFT_BOTTOM,
        value,
        theme::font(28.0, Weight::Bold),
        color,
        rect.width(),
    );
}

// --- The format ---

const FORMAT_HEIGHT: f32 = 36.0;
const FORMAT_GAP: f32 = 8.0;

/// Before compressing: once the copy is being made, its format is set.
fn can_pick_format(state: &State) -> bool {
    matches!(
        state,
        State::Chosen {
            verdict: Verdict::Squeeze(_),
            ..
        } | State::Failed {
            verdict: Verdict::Squeeze(_),
            ..
        }
    )
}

fn format_picker(ui: &mut Ui, column: &Column, compressor: &Compressor) {
    let label = column.row(ui, 14.0);
    paint_text(
        ui,
        label.min,
        Align2::LEFT_TOP,
        "FORMATO DE SAÍDA",
        theme::font(11.0, Weight::Bold),
        theme::TEXT_DIM,
        label.width(),
    );
    ui.add_space(8.0);
    let row = column.row(ui, FORMAT_HEIGHT);
    let count = Format::ALL.len() as f32;
    let width = (row.width() - FORMAT_GAP * (count - 1.0)) / count;
    let chosen = compressor.format();
    for (index, format) in Format::ALL.into_iter().enumerate() {
        let left = row.left() + index as f32 * (width + FORMAT_GAP);
        let rect = Rect::from_min_size(pos2(left, row.top()), egui::vec2(width, FORMAT_HEIGHT));
        if format_choice(ui, rect, format, format == chosen) {
            compressor.set_format(format);
        }
    }
    ui.add_space(8.0);
    let note = dialog::wrapped(
        ui,
        compressor.format().note(),
        13.0,
        theme::TEXT_MUTED,
        column.width,
        18.0,
    );
    let rect = column.row(ui, note.size().y);
    ui.painter().galley(rect.min, note, theme::TEXT_MUTED);
}

/// One of the format buttons: blurple when chosen.
fn format_choice(ui: &Ui, rect: Rect, format: Format, chosen: bool) -> bool {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("format", format.label())),
        Sense::click(),
    );
    let fill = match (chosen, response.hovered()) {
        (true, _) => theme::BLURPLE,
        (false, true) => theme::BG_ACTIVE,
        (false, false) => theme::BG_RAISED,
    };
    let text = if chosen { Color32::WHITE } else { theme::TEXT };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        format.label(),
        theme::font(14.0, Weight::Semibold),
        text,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

// --- What can be done ---

fn actions(ui: &mut Ui, column: &Column, state: &State, compressor: &Compressor) {
    match state {
        State::Empty | State::Reading { .. } => {}
        State::Unreadable { .. } => {
            let rect = column.row(ui, dialog::BUTTON_HEIGHT);
            if dialog::button(ui, rect, "Escolher outro vídeo", ButtonKind::Primary, true) {
                compressor.choose();
            }
        }
        State::Chosen { verdict, .. } => start_button(ui, column, verdict, compressor),
        State::Failed {
            verdict, message, ..
        } => {
            let text = dialog::wrapped(
                ui,
                &format!("Não deu certo: {message}"),
                14.0,
                theme::ERROR,
                column.width,
                20.0,
            );
            let rect = column.row(ui, text.size().y);
            ui.painter().galley(rect.min, text, theme::ERROR);
            ui.add_space(10.0);
            start_button(ui, column, verdict, compressor);
        }
        State::Working {
            progress, attempt, ..
        } => working(ui, column, *progress, *attempt, compressor),
        State::Done { output, .. } => done(ui, column, output, compressor),
    }
}

fn start_button(ui: &mut Ui, column: &Column, verdict: &Verdict, compressor: &Compressor) {
    let rect = column.row(ui, 44.0);
    let (label, enabled) = match verdict {
        Verdict::Squeeze(plan) if plan.expected_bytes > LIMIT_BYTES => {
            ("Compactar no máximo", true)
        }
        Verdict::Squeeze(_) => ("Compactar para caber em 20 MB", true),
        Verdict::Fits => ("Já cabe no Discord", false),
    };
    if dialog::button(ui, rect, label, ButtonKind::Primary, enabled) {
        compressor.start();
    }
}

fn working(ui: &mut Ui, column: &Column, progress: f32, attempt: u8, compressor: &Compressor) {
    let head = column.row(ui, 20.0);
    ui.painter().text(
        pos2(head.left(), head.center().y),
        Align2::LEFT_CENTER,
        format!("Compactando… {}%", (progress * 100.0).floor() as u32),
        theme::font(14.0, Weight::Semibold),
        theme::TEXT,
    );
    let note = if attempt > 1 {
        format!("Tentativa {attempt}: ajustando para não passar de 20 MB")
    } else {
        "Pode continuar usando a Janja enquanto isso".to_owned()
    };
    ui.painter().text(
        pos2(head.right(), head.center().y),
        Align2::RIGHT_CENTER,
        note,
        theme::font(12.0, Weight::Regular),
        theme::TEXT_DIM,
    );
    ui.add_space(10.0);
    let bar = column.row(ui, 8.0);
    ui.painter()
        .rect_filled(bar, CornerRadius::same(4), theme::BG_ACTIVE);
    let filled = Rect::from_min_size(
        bar.min,
        vec2(bar.width() * progress.clamp(0.0, 1.0), bar.height()),
    );
    ui.painter()
        .rect_filled(filled, CornerRadius::same(4), theme::BLURPLE);
    ui.add_space(14.0);
    let row = column.row(ui, dialog::BUTTON_HEIGHT);
    let label = "Cancelar";
    let width = dialog::button_width(ui, label);
    let cancel = Rect::from_min_size(
        pos2(row.right() - width, row.top()),
        vec2(width, row.height()),
    );
    if secondary_button(ui, cancel, label, true) {
        compressor.cancel();
    }
}

fn done(ui: &mut Ui, column: &Column, output: &Path, compressor: &Compressor) {
    let rect = column.row(ui, 72.0);
    card(ui, rect);
    ui.painter().rect_filled(
        Rect::from_min_size(rect.min, vec2(4.0, rect.height())),
        CornerRadius {
            nw: 8,
            sw: 8,
            ne: 0,
            se: 0,
        },
        theme::GREEN,
    );
    let mark = pos2(rect.left() + 20.0 + 18.0, rect.center().y);
    ui.painter().circle_filled(mark, 18.0, theme::GREEN);
    paint_icon(
        ui,
        Icon::Check,
        Rect::from_center_size(mark, vec2(22.0, 22.0)),
        Color32::WHITE,
    );
    let text_left = mark.x + 18.0 + 14.0;
    let text_width = rect.right() - 16.0 - text_left;
    paint_text(
        ui,
        pos2(text_left, rect.center().y - 2.0),
        Align2::LEFT_BOTTOM,
        "Pronto! Já dá para mandar no Discord",
        theme::font(15.0, Weight::Semibold),
        theme::TEXT,
        text_width,
    );
    paint_text(
        ui,
        pos2(text_left, rect.center().y + 2.0),
        Align2::LEFT_TOP,
        &format!("Salvo como {}", file_name(output)),
        theme::font(13.0, Weight::Regular),
        theme::TEXT_DIM,
        text_width,
    );

    ui.add_space(14.0);
    let row = column.row(ui, dialog::BUTTON_HEIGHT);
    let button_at = |left: f32, label: &str| {
        Rect::from_min_size(
            pos2(left, row.top()),
            vec2(dialog::button_width(ui, label), row.height()),
        )
    };
    let folder = button_at(row.left(), "Abrir pasta");
    let video = button_at(folder.right() + 10.0, "Abrir vídeo");
    let again_label = "Compactar outro";
    let again = button_at(
        row.right() - dialog::button_width(ui, again_label),
        again_label,
    );
    if dialog::button(ui, folder, "Abrir pasta", ButtonKind::Primary, true) {
        compress::reveal(output);
    }
    if secondary_button(ui, video, "Abrir vídeo", true) {
        compress::play(output);
    }
    if dialog::button(ui, again, again_label, ButtonKind::Ghost, true) {
        compressor.clear();
    }
}

// --- Pieces ---

/// A raised block on the page, the sidebar's color.
fn card(ui: &Ui, rect: Rect) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), theme::BG_SIDEBAR);
}

/// A gray button: the quieter choice next to a blurple one.
fn secondary_button(ui: &Ui, rect: Rect, label: &str, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.scope_id().with(("secondary", label)), sense);
    let hovered = enabled && response.hovered();
    let fill = if hovered {
        theme::BG_ACTIVE
    } else {
        theme::BG_RAISED
    };
    let text = if enabled {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font(14.0, Weight::Semibold),
        text,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_says_how_much_quality_goes() {
        let source = Source {
            bytes: 100_000_000,
            seconds: 60.0,
            width: 1920,
            height: 1080,
            fps: 60.0,
            has_audio: true,
            rotation: 0,
        };
        let Verdict::Squeeze(plan) = plan::verdict(&source) else {
            panic!("100 MB must be squeezed");
        };
        let telling = tell(&source, Outcome::Planned(plan));
        assert_eq!(telling.big, "−81%");
        assert_eq!(telling.after_value, "≈ 18,6 MB");
        assert_eq!(telling.big_color, theme::ERROR);
        assert!(telling.detail.contains("1920×1080 → 1280×720"));
        assert!(telling.detail.contains("60 fps"));
    }

    #[test]
    fn a_film_goes_to_the_strongest_squeeze() {
        let source = Source {
            bytes: 3_011_000_000,
            seconds: 8160.0,
            width: 1920,
            height: 800,
            fps: 24.0,
            has_audio: true,
            rotation: 0,
        };
        let Verdict::Squeeze(plan) = plan::verdict(&source) else {
            panic!("a film must be squeezed");
        };
        let telling = tell(&source, Outcome::Planned(plan));
        assert_eq!(telling.after_label, "NA COMPACTAÇÃO MÁXIMA");
        assert!(
            telling.after_value.starts_with("≈ 2"),
            "{}",
            telling.after_value
        );
        assert!(
            telling.detail.contains("corte para até 10 min"),
            "{}",
            telling.detail
        );
        assert_eq!(
            tell(&source, Outcome::Made(250_000_000)).after_color,
            theme::ERROR
        );
    }

    #[test]
    fn a_video_that_fits_loses_nothing() {
        let source = Source {
            bytes: 12_000_000,
            seconds: 30.0,
            width: 1280,
            height: 720,
            fps: 30.0,
            has_audio: false,
            rotation: 0,
        };
        let telling = tell(&source, Outcome::Fits);
        assert_eq!(telling.big, "0%");
        assert_eq!(telling.after_value, "12,0 MB");
    }
}
