//! The Transmitir dialog's right column (`.desk-settings`): quality chips with Potato,
//! the upload estimate, and the live's sound with the per-app list.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};

use super::dialog;
use super::theme::{self, Weight};
use super::transmit::{Apps, TransmitDialog};
use super::widgets::{Icon, paint_icon, paint_text};
use crate::broadcast::audio::AudioApp;
use crate::broadcast::choice::{Choice, app_label};
use crate::broadcast::quality::{
    AudioQuality, BITRATE_LEVELS, FRAMERATES, RESOLUTIONS, upload_estimate,
};

const PADDING: egui::Vec2 = egui::Vec2::new(20.0, 18.0);
const LABEL_SIZE: f32 = 11.0;
const LABEL_HEIGHT: f32 = 14.0;
const CHIP_HEIGHT: f32 = 30.0;
const CHIP_GAP: f32 = 6.0;
const LOCKED_OPACITY: f32 = 0.45;
const APP_ROW_HEIGHT: f32 = 38.0;
const APP_GAP: f32 = 4.0;
const APP_LIST_MAX: f32 = 180.0;
const NOTE_LINE: f32 = 12.0 * 1.4;

/// Paints the column inside `rect`; returns the height its content wants.
pub fn show(ui: &mut Ui, rect: Rect, dialog: &mut TransmitDialog) -> f32 {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let wanted = dialog.settings_height;
    let mut height = wanted;
    egui::ScrollArea::vertical()
        .id_salt("janja-transmit-settings")
        .max_height(rect.height())
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let (space, _) =
                ui.allocate_exact_size(vec2(rect.width(), wanted.max(1.0)), Sense::hover());
            height = paint(ui, space, dialog);
        });
    if (height - wanted).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    height
}

fn paint(ui: &mut Ui, space: Rect, dialog: &mut TransmitDialog) -> f32 {
    let left = space.left() + PADDING.x;
    let width = space.width() - 2.0 * PADDING.x;
    let mut y = space.top() + PADDING.y;
    let mut changed = false;

    y += 2.0;
    paint_label(ui, pos2(left, y + 4.0), "Qualidade");
    if potato_pill(ui, pos2(left + width, y), dialog.choice.potato) {
        dialog.choice.potato = !dialog.choice.potato;
        changed = true;
    }
    y += 22.0 + 8.0;
    changed |= quality_chips(ui, left, &mut y, &mut dialog.choice);
    y += paint_estimate(ui, pos2(left, y + 4.0), width, &dialog.choice) + 4.0 + 20.0;

    paint_label(ui, pos2(left, y), "Áudio da live");
    y += LABEL_HEIGHT + 8.0;
    let (toggled, row_height) = audio_row(ui, pos2(left, y), width, dialog.choice.audio);
    if toggled {
        dialog.choice.audio = !dialog.choice.audio;
        changed = true;
    }
    y += row_height;
    if dialog.choice.audio {
        y += 10.0;
        changed |= audio_quality(ui, left, width, &mut y, &mut dialog.choice);
        changed |= app_list(ui, left, width, &mut y, dialog);
    }
    if changed {
        dialog.save_choice();
    }
    y + PADDING.y - space.top()
}

fn click(
    ui: &Ui,
    rect: Rect,
    salt: impl std::hash::Hash + std::fmt::Debug,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.scope_id().with(("settings", salt)), sense);
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// `.desk-label`: small, bold, spaced capitals.
fn paint_label(ui: &Ui, pos: Pos2, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: theme::font(LABEL_SIZE, Weight::Bold),
            color: theme::TEXT_DIM,
            extra_letter_spacing: LABEL_SIZE * 0.04,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(pos, galley, theme::TEXT_DIM);
}

/// `.desk-potato`, right-aligned at `top_right`. True when clicked.
fn potato_pill(ui: &Ui, top_right: Pos2, on: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        "🥔 Potato".to_owned(),
        theme::font(12.0, Weight::Semibold),
        theme::TEXT_MUTED,
    );
    let size = vec2(galley.size().x + 10.0 + 10.0, 22.0);
    let rect = Rect::from_min_size(pos2(top_right.x - size.x, top_right.y), size);
    let response = click(ui, rect, "potato", true).on_hover_text(
        "Modo Potato: 720p 30 fps numa versão só e som leve. O mínimo de processador e internet.",
    );
    let (border, fill, text) = if on {
        (
            theme::GREEN,
            Color32::from_rgba_unmultiplied(35, 165, 89, 38),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (theme::BG_ACTIVE, theme::BG_SIDEBAR, theme::TEXT)
    } else {
        (theme::BG_RAISED, theme::BG_SIDEBAR, theme::TEXT_MUTED)
    };
    let rounding = CornerRadius::same(255);
    ui.painter().rect_filled(rect, rounding, fill);
    ui.painter().rect_stroke(
        rect,
        rounding,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "🥔 Potato",
        theme::font(12.0, Weight::Semibold),
        text,
    );
    response.clicked()
}

/// One row of `.desk-chip`s; returns the picked value, if any.
fn chip_row<T: Copy + PartialEq>(
    ui: &Ui,
    pos: Pos2,
    items: &[(T, String)],
    current: T,
    locked: bool,
) -> Option<T> {
    let mut x = pos.x;
    let mut picked = None;
    for (index, (value, label)) in items.iter().enumerate() {
        let galley = ui.painter().layout_no_wrap(
            label.clone(),
            theme::font(13.0, Weight::Semibold),
            theme::TEXT_MUTED,
        );
        let rect = Rect::from_min_size(pos2(x, pos.y), vec2(galley.size().x + 24.0, CHIP_HEIGHT));
        x = rect.right() + CHIP_GAP;
        let response = click(ui, rect, (pos.y as i32, index), !locked);
        let on = *value == current;
        let (border, fill, text) = match (on, response.hovered() && !locked) {
            (true, _) => (theme::BLURPLE, theme::BLURPLE_SOFT, Color32::WHITE),
            (false, true) => (theme::BG_ACTIVE, theme::BG_SIDEBAR, theme::TEXT),
            (false, false) => (theme::BG_RAISED, theme::BG_SIDEBAR, theme::TEXT_MUTED),
        };
        let fade = |color: Color32| {
            if locked {
                color.gamma_multiply(LOCKED_OPACITY)
            } else {
                color
            }
        };
        let rounding = CornerRadius::same(6);
        ui.painter().rect_filled(rect, rounding, fade(fill));
        ui.painter().rect_stroke(
            rect,
            rounding,
            Stroke::new(1.0, fade(border)),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0),
            galley,
            fade(text),
        );
        if response.clicked() {
            picked = Some(*value);
        }
    }
    picked
}

fn quality_chips(ui: &Ui, left: f32, y: &mut f32, choice: &mut Choice) -> bool {
    let locked = choice.potato;
    let resolutions: Vec<_> = RESOLUTIONS
        .iter()
        .map(|r| (*r, r.label().to_owned()))
        .collect();
    let framerates: Vec<_> = FRAMERATES
        .iter()
        .map(|f| (*f, format!("{f} fps")))
        .collect();
    let levels: Vec<_> = BITRATE_LEVELS
        .iter()
        .map(|(b, l)| (*b, (*l).to_owned()))
        .collect();
    let mut changed = false;
    if let Some(value) = chip_row(ui, pos2(left, *y), &resolutions, choice.resolution, locked) {
        choice.resolution = value;
        changed = true;
    }
    *y += CHIP_HEIGHT + 8.0;
    if let Some(value) = chip_row(ui, pos2(left, *y), &framerates, choice.fps, locked) {
        choice.fps = value;
        changed = true;
    }
    *y += CHIP_HEIGHT + 8.0;
    if let Some(value) = chip_row(ui, pos2(left, *y), &levels, choice.bitrate, locked) {
        choice.bitrate = value;
        changed = true;
    }
    *y += CHIP_HEIGHT + 8.0;
    changed
}

/// `.desk-estimate`; returns its height.
fn paint_estimate(ui: &Ui, pos: Pos2, width: f32, choice: &Choice) -> f32 {
    let audio_kbps = if choice.audio {
        choice.effective_audio_quality().preset().bitrate_kbps
    } else {
        0
    };
    let text = upload_estimate(choice.quality(), audio_kbps);
    let galley = dialog::wrapped(ui, &text, 12.0, theme::TEXT_MUTED, width - 23.0, 16.0);
    let rect = Rect::from_min_size(pos, vec2(width, galley.size().y + 16.0));
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(88, 101, 242, 26),
    );
    ui.painter().rect_filled(
        Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
        CornerRadius {
            nw: 4,
            sw: 4,
            ne: 0,
            se: 0,
        },
        theme::BLURPLE,
    );
    ui.painter().galley(
        pos2(rect.left() + 13.0, rect.top() + 8.0),
        galley,
        theme::TEXT_MUTED,
    );
    rect.height()
}

/// `.desk-switch`: big (40×24) or small (34×20). True when clicked.
fn switch(ui: &Ui, rect: Rect, on: bool, salt: &str) -> bool {
    let response = click(ui, rect, ("switch", salt), true);
    let progress = ui
        .ctx()
        .animate_bool(ui.scope_id().with(("switch-anim", salt)), on);
    let track = theme::TEXT_DIM.lerp_to_gamma(theme::GREEN, progress);
    let rounding = CornerRadius::same((rect.height() / 2.0) as u8);
    ui.painter().rect_filled(rect, rounding, track);
    let knob = rect.height() - 6.0;
    let travel = rect.width() - rect.height();
    let center = pos2(
        rect.left() + 3.0 + knob / 2.0 + travel * progress,
        rect.center().y,
    );
    ui.painter()
        .circle_filled(center, knob / 2.0, Color32::WHITE);
    response.clicked()
}

/// `.desk-audio-row`: the speaker, "Som dos apps" over a wrapping line, and the switch.
/// Returns whether it was toggled, and its height.
fn audio_row(ui: &Ui, top_left: Pos2, width: f32, on: bool) -> (bool, f32) {
    let small = if on {
        "Desligue os apps que não devem tocar na live."
    } else {
        "Desligado: a live vai sem som."
    };
    let text_left = top_left.x + 10.0 + 20.0 + 10.0;
    let text_width = width - 10.0 - 20.0 - 10.0 - 10.0 - 40.0 - 10.0;
    let small_galley = dialog::wrapped(ui, small, 12.0, theme::TEXT_DIM, text_width, 16.0);
    let text_height = 18.0 + small_galley.size().y;
    let rect = Rect::from_min_size(top_left, vec2(width, text_height.max(24.0) + 20.0));
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), theme::BG_SIDEBAR);
    let middle = rect.center().y;
    let icon = Rect::from_min_size(pos2(rect.left() + 10.0, middle - 10.0), vec2(20.0, 20.0));
    let color = if on { theme::GREEN } else { theme::TEXT_DIM };
    paint_icon(ui, Icon::Speaker, icon, color);
    let text_top = middle - text_height / 2.0;
    paint_text(
        ui,
        pos2(text_left, text_top),
        Align2::LEFT_TOP,
        "Som dos apps",
        theme::font(14.0, Weight::Bold),
        theme::TEXT,
        text_width,
    );
    ui.painter().galley(
        pos2(text_left, text_top + 18.0),
        small_galley,
        theme::TEXT_DIM,
    );
    let toggle = Rect::from_min_size(
        pos2(rect.right() - 10.0 - 40.0, middle - 12.0),
        vec2(40.0, 24.0),
    );
    (switch(ui, toggle, on, "audio"), rect.height())
}

fn audio_quality(ui: &Ui, left: f32, width: f32, y: &mut f32, choice: &mut Choice) -> bool {
    paint_label(ui, pos2(left, *y), "Qualidade do som");
    *y += LABEL_HEIGHT + 8.0;
    let current = choice.effective_audio_quality();
    let items: Vec<(AudioQuality, String)> = AudioQuality::ALL
        .iter()
        .map(|quality| (*quality, quality.preset().label.to_owned()))
        .collect();
    let picked = chip_row(ui, pos2(left, *y), &items, current, choice.potato);
    *y += CHIP_HEIGHT;
    let preset = current.preset();
    let hint = if choice.potato {
        "fixo no Modo Potato"
    } else {
        preset.hint
    };
    *y += note(
        ui,
        left,
        width,
        *y,
        &format!("{} kbps · {hint}", preset.bitrate_kbps),
    );
    match picked {
        Some(quality) => {
            choice.audio_quality = quality;
            true
        }
        None => false,
    }
}

/// `.desk-audio-note`; returns the height it takes with its top margin.
fn note(ui: &Ui, left: f32, width: f32, y: f32, text: &str) -> f32 {
    let galley = dialog::wrapped(ui, text, 12.0, theme::TEXT_DIM, width - 4.0, NOTE_LINE);
    let height = galley.size().y;
    ui.painter()
        .galley(pos2(left + 2.0, y + 8.0), galley, theme::TEXT_DIM);
    8.0 + height
}

fn app_list(ui: &mut Ui, left: f32, width: f32, y: &mut f32, dialog: &mut TransmitDialog) -> bool {
    let apps = match &dialog.apps {
        Apps::Unavailable => {
            *y += note(
                ui,
                left,
                width,
                *y,
                "A escolha por app não está disponível neste PC: vai o som do computador inteiro.",
            );
            return false;
        }
        Apps::Searching => {
            *y += note(ui, left, width, *y, "Procurando apps com som…");
            return false;
        }
        Apps::Listed(apps) => apps.clone(),
    };
    *y += 8.0;
    let mut toggled = None;
    if apps.is_empty() {
        *y += note(ui, left, width, *y - 8.0, "Nenhum app tocando som agora.") - 8.0;
    } else {
        let content = apps.len() as f32 * (APP_ROW_HEIGHT + APP_GAP) - APP_GAP;
        let list = Rect::from_min_size(pos2(left, *y), vec2(width, content.min(APP_LIST_MAX)));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt("janja-transmit-apps")
            .max_height(list.height())
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let (space, _) = ui.allocate_exact_size(vec2(width, content), Sense::hover());
                for (index, app) in apps.iter().enumerate() {
                    let row = Rect::from_min_size(
                        pos2(
                            space.left(),
                            space.top() + index as f32 * (APP_ROW_HEIGHT + APP_GAP),
                        ),
                        vec2(width, APP_ROW_HEIGHT),
                    );
                    if app_row(ui, row, app, !dialog.choice.is_excluded(&app.exe)) {
                        toggled = Some(app.exe.clone());
                    }
                }
            });
        *y = list.bottom();
    }
    let playing: Vec<String> = apps.iter().map(|app| app.exe.to_lowercase()).collect();
    let always_out: Vec<String> = dialog
        .choice
        .excluded_apps
        .iter()
        .filter(|exe| !playing.contains(exe))
        .map(|exe| app_label(exe))
        .collect();
    if !always_out.is_empty() {
        let text = format!("Sempre fora da live: {}.", always_out.join(", "));
        *y += note(ui, left, width, *y, &text);
    }
    *y += note(
        ui,
        left,
        width,
        *y,
        "Apps que começarem a tocar depois entram na live, menos os desligados.",
    );
    match toggled {
        Some(exe) => {
            dialog.choice.toggle_app(&exe);
            true
        }
        None => false,
    }
}

/// `.desk-app`: initial, name, level meter (or "fora da live"), small switch.
fn app_row(ui: &Ui, rect: Rect, app: &AudioApp, included: bool) -> bool {
    let label = app_label(&app.exe);
    let hovered = ui.rect_contains_pointer(rect);
    let fade = |color: Color32| {
        if included {
            color
        } else {
            color.gamma_multiply(0.7)
        }
    };
    let fill = if hovered {
        theme::BG_HOVER
    } else {
        theme::BG_SIDEBAR
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), fade(fill));
    let inner = rect.shrink2(vec2(10.0, 7.0));
    let square = Rect::from_min_size(inner.min, vec2(24.0, 24.0));
    ui.painter()
        .rect_filled(square, CornerRadius::same(6), fade(theme::BG_ACTIVE));
    let initial: String = label
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    ui.painter().text(
        square.center(),
        Align2::CENTER_CENTER,
        initial,
        theme::font(12.0, Weight::Bold),
        fade(theme::TEXT),
    );
    let toggle = Rect::from_min_size(
        pos2(inner.right() - 34.0, inner.center().y - 10.0),
        vec2(34.0, 20.0),
    );
    let level_right = toggle.left() - 10.0;
    let level_left = if included {
        let meter = Rect::from_min_size(
            pos2(level_right - 56.0, inner.center().y - 2.0),
            vec2(56.0, 4.0),
        );
        ui.painter()
            .rect_filled(meter, CornerRadius::same(2), theme::BG_DEEP);
        let share = (app.peak * 2.0).clamp(0.0, 1.0);
        if share > 0.0 {
            let filled =
                Rect::from_min_size(meter.min, vec2(meter.width() * share, meter.height()));
            ui.painter()
                .rect_filled(filled, CornerRadius::same(2), theme::GREEN);
        }
        meter.left()
    } else {
        paint_text(
            ui,
            pos2(level_right, inner.center().y),
            Align2::RIGHT_CENTER,
            "fora da live",
            theme::font(11.0, Weight::Regular),
            fade(theme::TEXT_DIM),
            80.0,
        )
        .left()
    };
    let name_left = square.right() + 10.0;
    let name = paint_text(
        ui,
        pos2(name_left, inner.center().y),
        Align2::LEFT_CENTER,
        &label,
        theme::font(14.0, Weight::Semibold),
        fade(theme::TEXT),
        level_left - 10.0 - name_left,
    );
    ui.interact(
        name,
        ui.scope_id().with(("app-name", &app.exe)),
        Sense::hover(),
    )
    .on_hover_text(&app.exe);
    switch(ui, toggle, included, &app.exe)
}
