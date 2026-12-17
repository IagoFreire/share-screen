//! "Em quem você votou?" (votePoll.ts + votePoll.css): the second-round duel shown when
//! the app opens, until a user gets through once. Nothing is stored or sent anywhere but
//! the pass itself; the answer only decides whether the app opens or closes.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Image, Mesh, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2,
};

use super::theme::{self, Weight};
use crate::broadcast::sounds;

const BACKGROUND: Color32 = Color32::from_rgb(0x09, 0x09, 0x0b);
const RED: Color32 = Color32::from_rgb(0xe5, 0x38, 0x3b);
const BLUE: Color32 = Color32::from_rgb(0x2f, 0x49, 0xc4);
const URNA_SCREEN: Color32 = Color32::from_rgb(0xd9, 0xdc, 0xcb);
const URNA_TEXT: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);

/// How long the urna's "FIM" stays up before the app opens.
const CONFIRM: Duration = Duration::from_millis(1400);
/// Countdown before the app closes.
const FAREWELL_SECONDS: u64 = 3;
/// `260ms var(--poll-ease)` and friends.
const HOVER_SECONDS: f32 = 0.26;
const PHOTO_SECONDS: f32 = 0.4;
const CTA_SECONDS: f32 = 0.2;
const RESULT_SECONDS: f32 = 0.24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vote {
    Lula,
    Bolsonaro,
}

pub enum Outcome {
    /// Into the app.
    Pass,
    /// The app closes.
    Close,
}

struct Candidate {
    vote: Vote,
    name: &'static str,
    party: &'static str,
    number: &'static str,
    uri: &'static str,
    photo: &'static [u8],
    /// The photo's width over its height.
    aspect: f32,
    color: Color32,
    glow: Color32,
}

const LULA: Candidate = Candidate {
    vote: Vote::Lula,
    name: "Lula",
    party: "PT",
    number: "13",
    uri: "bytes://poll-lula.png",
    photo: include_bytes!("../../assets/poll-lula.png"),
    aspect: 745.0 / 800.0,
    color: RED,
    glow: Color32::from_rgba_unmultiplied_const(229, 56, 59, 153),
};

const FLAVIO: Candidate = Candidate {
    vote: Vote::Bolsonaro,
    name: "Flávio Bolsonaro",
    party: "PL",
    number: "22",
    uri: "bytes://poll-flavio.png",
    photo: include_bytes!("../../assets/poll-flavio.png"),
    aspect: 576.0 / 800.0,
    color: BLUE,
    glow: Color32::from_rgba_unmultiplied_const(47, 73, 196, 166),
};

/// CSS's `clamp(min, vw * share, max)`.
fn clamp(min: f32, width: f32, share: f32, max: f32) -> f32 {
    (width * share).clamp(min, max)
}

#[derive(Default)]
pub struct VotePoll {
    chosen: Option<(Vote, Instant)>,
}

impl VotePoll {
    /// Draws the poll over `rect`; says when it is over.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect) -> Option<Outcome> {
        ui.ctx().request_repaint();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, BACKGROUND);
        let head_bottom = paint_head(ui, rect);
        let duel = Rect::from_min_max(pos2(rect.left(), head_bottom), rect.max);

        let chosen = self.chosen.map(|(vote, _)| vote);
        let halves = [
            (
                &LULA,
                Rect::from_min_max(duel.min, pos2(duel.center().x, duel.bottom())),
            ),
            (
                &FLAVIO,
                Rect::from_min_max(pos2(duel.center().x, duel.top()), duel.max),
            ),
        ];
        let hovered: Vec<bool> = halves
            .iter()
            .map(|(candidate, half)| {
                let response = ui.interact(
                    *half,
                    ui.scope_id().with(("poll-side", candidate.number)),
                    Sense::click(),
                );
                if chosen.is_none() && response.clicked() {
                    self.choose(candidate.vote);
                }
                if chosen.is_none() && response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                chosen.is_none() && response.hovered()
            })
            .collect();
        let any_hovered = hovered.iter().any(|h| *h);
        for ((candidate, half), hover) in halves.iter().zip(&hovered) {
            let dimmed = any_hovered && !hover;
            paint_side(ui, *half, rect.width(), candidate, *hover, dimmed);
            if chosen.is_some_and(|vote| vote != candidate.vote) {
                ui.painter_at(*half)
                    .rect_filled(*half, 0.0, BACKGROUND.gamma_multiply(0.85));
            }
        }
        paint_divider(ui, duel);
        paint_versus(ui, duel);
        self.result(ui, rect)
    }

    fn choose(&mut self, vote: Vote) {
        if self.chosen.is_none() {
            sounds::play_urna();
            self.chosen = Some((vote, Instant::now()));
        }
    }

    fn result(&self, ui: &Ui, rect: Rect) -> Option<Outcome> {
        let (vote, at) = self.chosen?;
        let elapsed = at.elapsed();
        let fade = (elapsed.as_secs_f32() / RESULT_SECONDS).min(1.0);
        match vote {
            Vote::Bolsonaro => {
                paint_confirmed(ui, rect, fade);
                (elapsed >= CONFIRM).then_some(Outcome::Pass)
            }
            Vote::Lula => {
                let left = FAREWELL_SECONDS.saturating_sub(elapsed.as_secs());
                paint_farewell(ui, rect, fade, left);
                (left == 0).then_some(Outcome::Close)
            }
        }
    }
}

/// Text with CSS `letter-spacing` in ems.
fn spaced(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    em: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let spacing = font.size * em;
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    ui.painter().layout_job(job)
}

/// The kicker, the title and the line under it; returns where the duel starts.
fn paint_head(ui: &Ui, rect: Rect) -> f32 {
    let painter = ui.painter();
    let center = rect.center().x;
    let mut top = rect.top() + 26.0;

    let kicker = spaced(
        ui,
        "ELEIÇÕES 2026 · 2º TURNO",
        theme::font(11.0, Weight::Bold),
        theme::TEXT_MUTED,
        0.18,
    );
    let dot = 7.0;
    let width = dot + 8.0 + kicker.size().x;
    let left = center - width / 2.0;
    let line = kicker.size().y;
    let time = ui.input(|input| input.time) as f32;
    let pulse = 1.0 - 0.7 * (0.5 - 0.5 * (time * std::f32::consts::TAU / 1.6).cos());
    painter.circle_filled(
        pos2(left + dot / 2.0, top + line / 2.0),
        dot / 2.0,
        RED.gamma_multiply(pulse),
    );
    painter.galley(pos2(left + dot + 8.0, top), kicker, theme::TEXT_MUTED);
    top += line + 10.0;

    let title_size = clamp(32.0, rect.width(), 0.044, 56.0);
    let title = painter.layout_no_wrap(
        "Em quem você votou?".into(),
        theme::serif_bold(title_size),
        theme::TEXT,
    );
    painter.galley(
        pos2(center - title.size().x / 2.0, top),
        title.clone(),
        theme::TEXT,
    );
    top += title_size * 1.05 + 6.0;

    let sub = painter.layout_no_wrap(
        "Responda para entrar na Janja.".into(),
        theme::font(14.0, Weight::Regular),
        theme::TEXT_MUTED,
    );
    painter.galley(
        pos2(center - sub.size().x / 2.0, top),
        sub.clone(),
        theme::TEXT_MUTED,
    );
    top + sub.size().y
}

/// A radial glow: `color` at `center`, fading to nothing at the ellipse's edge.
fn radial(painter: &egui::Painter, center: Pos2, radius: egui::Vec2, color: Color32) {
    const SEGMENTS: u32 = 64;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for index in 0..=SEGMENTS {
        let angle = index as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        let point = center + vec2(angle.cos() * radius.x, angle.sin() * radius.y);
        mesh.colored_vertex(point, Color32::TRANSPARENT);
    }
    for index in 1..=SEGMENTS {
        mesh.add_triangle(0, index, index + 1);
    }
    painter.add(mesh);
}

/// A top-to-bottom gradient over `rect`.
fn vertical(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

fn paint_side(
    ui: &mut Ui,
    side: Rect,
    window_width: f32,
    candidate: &Candidate,
    hovered: bool,
    dimmed: bool,
) {
    let ctx = ui.ctx();
    let id = ui.scope_id().with(("poll", candidate.number));
    let lit = ctx.animate_bool_with_time(id.with("lit"), hovered, HOVER_SECONDS);
    let dim = ctx.animate_bool_with_time(id.with("dim"), dimmed, HOVER_SECONDS);
    let grow = ctx.animate_bool_with_time(id.with("grow"), hovered, PHOTO_SECONDS);
    let cta = ctx.animate_bool_with_time(id.with("cta"), hovered, CTA_SECONDS);
    let painter = ui.painter_at(side);
    let is_left = candidate.vote == Vote::Lula;

    // The glow: ellipse 70% × 75% at 50% 70%, from .55 to full on hover.
    let glow_center = pos2(side.center().x, side.top() + side.height() * 0.7);
    let radius = vec2(side.width() * 0.7, side.height() * 0.75) * 0.7;
    radial(
        &painter,
        glow_center,
        radius,
        candidate.glow.gamma_multiply(0.55 + 0.45 * lit),
    );

    // The urna number, huge and faint behind the photo.
    let number_size = clamp(160.0, window_width, 0.24, 320.0);
    let number_color = Color32::from_white_alpha((12.75 + 12.75 * lit) as u8);
    let number = painter.layout_no_wrap(
        candidate.number.into(),
        theme::serif_bold(number_size),
        number_color,
    );
    let number_top = side.top() - side.height() * 0.02;
    let number_left = if is_left {
        side.left() + side.width() * 0.04
    } else {
        side.right() - side.width() * 0.04 - number.size().x
    };
    painter.galley(pos2(number_left, number_top), number, number_color);

    // The photo, standing on the bottom edge; it grows a little on hover.
    let scale = 1.0 + 0.04 * grow;
    let height = side.height() * 0.94 * scale;
    let width = height * candidate.aspect;
    let photo = Rect::from_min_max(
        pos2(side.center().x - width / 2.0, side.bottom() - height),
        pos2(side.center().x + width / 2.0, side.bottom()),
    );
    // `.poll-side { overflow: hidden }`: the photo stays inside its half.
    let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(side));
    clipped.set_clip_rect(side.intersect(ui.clip_rect()));
    Image::from_bytes(candidate.uri, candidate.photo)
        .fit_to_exact_size(photo.size())
        .paint_at(&clipped, photo);

    // Bottom shade so the name reads over the photo.
    let shade = Rect::from_min_max(
        pos2(side.left(), side.bottom() - side.height() * 0.42),
        side.max,
    );
    vertical(
        &painter,
        shade,
        Color32::TRANSPARENT,
        Color32::from_rgba_unmultiplied(5, 5, 7, 235),
    );

    paint_tag(ui, &painter, side, window_width, candidate, cta);

    if dim > 0.0 {
        painter.rect_filled(side, 0.0, Color32::from_black_alpha((140.0 * dim) as u8));
    }
}

/// The name, "PT · 13" and the "Votei nele" pill, at the bottom corner.
fn paint_tag(
    ui: &Ui,
    painter: &egui::Painter,
    side: Rect,
    window_width: f32,
    candidate: &Candidate,
    cta: f32,
) {
    let is_left = candidate.vote == Vote::Lula;
    let name_size = clamp(30.0, window_width, 0.036, 48.0);
    let name = painter.layout_no_wrap(
        candidate.name.into(),
        theme::serif_bold(name_size),
        theme::TEXT,
    );
    let party = spaced(
        ui,
        &format!("{} · {}", candidate.party, candidate.number),
        theme::font(12.0, Weight::Bold),
        theme::TEXT_MUTED,
        0.14,
    );
    let label = painter.layout_no_wrap(
        "Votei nele".into(),
        theme::font(14.0, Weight::Bold),
        Color32::WHITE,
    );
    let pill = label.size() + vec2(40.0, 20.0);

    let bottom = side.bottom() - 26.0;
    let pill_top = bottom - pill.y;
    let party_top = pill_top - 12.0 - 4.0 - party.size().y;
    let name_top = party_top - 4.0 - name_size;
    let x = |width: f32| {
        if is_left {
            side.left() + 32.0
        } else {
            side.right() - 32.0 - width
        }
    };
    let shadow = Color32::from_black_alpha(110);
    painter.galley(
        pos2(x(name.size().x) + 1.0, name_top + 2.0),
        name.clone(),
        shadow,
    );
    painter.galley(pos2(x(name.size().x), name_top), name.clone(), theme::TEXT);
    painter.galley(
        pos2(x(party.size().x), party_top),
        party.clone(),
        theme::TEXT_MUTED,
    );

    if cta > 0.0 {
        let rise = 8.0 * (1.0 - cta);
        let rect = Rect::from_min_size(pos2(x(pill.x), pill_top + rise), pill);
        painter.rect_filled(
            rect,
            CornerRadius::same(255),
            candidate.color.gamma_multiply(cta),
        );
        painter.galley(
            rect.center() - label.size() / 2.0,
            label,
            Color32::WHITE.gamma_multiply(cta),
        );
    }
}

/// The thin line between the halves, fading in from the top.
fn paint_divider(ui: &Ui, duel: Rect) {
    let x = duel.center().x;
    let top = duel.top() + duel.height() * 0.08;
    let solid = top + (duel.bottom() - top) * 0.3;
    let line = Color32::from_white_alpha(41);
    let painter = ui.painter();
    vertical(
        painter,
        Rect::from_min_max(pos2(x - 0.5, top), pos2(x + 0.5, solid)),
        Color32::TRANSPARENT,
        line,
    );
    painter.rect_filled(
        Rect::from_min_max(pos2(x - 0.5, solid), pos2(x + 0.5, duel.bottom())),
        0.0,
        line,
    );
}

fn paint_versus(ui: &Ui, duel: Rect) {
    let center = pos2(duel.center().x, duel.top() + duel.height() * 0.46);
    let painter = ui.painter();
    painter.circle(
        center,
        27.0,
        Color32::from_rgb(0x11, 0x11, 0x14),
        Stroke::new(1.0, Color32::from_white_alpha(41)),
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        "×",
        theme::serif_bold(24.0),
        theme::TEXT_MUTED,
    );
}

/// The urna's grey-green screen with its "FIM".
fn paint_confirmed(ui: &Ui, rect: Rect, fade: f32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, URNA_SCREEN.gamma_multiply(fade));
    let color = URNA_TEXT.gamma_multiply(fade);
    let label = spaced(
        ui,
        "VOTO CONFIRMADO",
        theme::font(14.0, Weight::Bold),
        color,
        0.24,
    );
    let fim_size = clamp(120.0, rect.width(), 0.2, 220.0);
    let fim = spaced(ui, "FIM", theme::black(fim_size), color, 0.04);
    let height = label.size().y + 10.0 + fim_size;
    let top = rect.center().y - height / 2.0;
    painter.galley(
        pos2(rect.center().x - label.size().x / 2.0, top),
        label.clone(),
        color,
    );
    let fim_top = top + label.size().y + 10.0;
    painter.galley(
        pos2(rect.center().x - fim.size().x / 2.0, fim_top),
        fim,
        color,
    );
}

/// "Aqui não, companheiro." and the countdown to closing.
fn paint_farewell(ui: &Ui, rect: Rect, fade: f32, left: u64) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        0.0,
        Color32::from_rgba_unmultiplied(9, 9, 11, 240).gamma_multiply(fade),
    );
    let glow_center = pos2(rect.center().x, rect.top() + rect.height() * 0.45);
    let reach = 0.6 * (rect.width() / 2.0).hypot(rect.height() * 0.55);
    radial(
        &painter,
        glow_center,
        vec2(reach, reach),
        Color32::from_rgba_unmultiplied(229, 56, 59, 89).gamma_multiply(fade),
    );

    let bye_size = clamp(36.0, rect.width(), 0.05, 64.0);
    let text = theme::TEXT.gamma_multiply(fade);
    let muted = theme::TEXT_MUTED.gamma_multiply(fade);
    let bye = painter.layout_no_wrap(
        "Aqui não, companheiro.".into(),
        theme::serif_bold(bye_size),
        text,
    );

    let mut job = egui::text::LayoutJob::default();
    let format = |color, weight| egui::TextFormat {
        font_id: theme::font(16.0, weight),
        color,
        ..Default::default()
    };
    job.append("A Janja fecha em ", 0.0, format(muted, Weight::Regular));
    job.append(&left.to_string(), 0.0, format(text, Weight::Bold));
    job.append("…", 0.0, format(muted, Weight::Regular));
    let sub = painter.layout_job(job);

    let height = bye.size().y + 10.0 + sub.size().y;
    let top = rect.center().y - height / 2.0;
    painter.galley(
        pos2(rect.center().x - bye.size().x / 2.0, top),
        bye.clone(),
        text,
    );
    let sub_top = top + bye.size().y + 10.0;
    painter.galley(
        pos2(rect.center().x - sub.size().x / 2.0, sub_top),
        sub,
        muted,
    );
}
