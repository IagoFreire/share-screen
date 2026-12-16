//! Small pieces every screen draws: icons (shell.ts's ICONS), avatars (dom.ts), the
//! "AO VIVO" badge, and text placed by hand.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Image, Pos2, Rect, Stroke, Ui, Vec2, pos2,
};

use super::theme::{self, Weight};

/// shell.ts's ICONS, painted white so a tint gives them any color (`currentColor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Speaker,
    Screen,
    Logout,
    Phone,
    Minimize,
    Maximize,
    Close,
}

impl Icon {
    fn uri(self) -> &'static str {
        match self {
            Self::Speaker => "bytes://icon-speaker.svg",
            Self::Screen => "bytes://icon-screen.svg",
            Self::Logout => "bytes://icon-logout.svg",
            Self::Phone => "bytes://icon-phone.svg",
            Self::Minimize => "bytes://icon-minimize.svg",
            Self::Maximize => "bytes://icon-maximize.svg",
            Self::Close => "bytes://icon-close.svg",
        }
    }

    fn svg(self) -> &'static str {
        match self {
            Self::Speaker => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M11.4 3.2a1 1 0 0 1 1.6.8v16a1 1 0 0 1-1.6.8L6.7 17H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2h2.7l4.7-3.8zM15.5 8.5a1 1 0 0 1 1.4 0 5 5 0 0 1 0 7 1 1 0 0 1-1.4-1.4 3 3 0 0 0 0-4.2 1 1 0 0 1 0-1.4zm2.8-2.8a1 1 0 0 1 1.4 0 9 9 0 0 1 0 12.6 1 1 0 0 1-1.4-1.4 7 7 0 0 0 0-9.8 1 1 0 0 1 0-1.4z"/></svg>"##
            }
            Self::Screen => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M4 4h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-6v2h3v2H7v-2h3v-2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zm0 2v10h16V6H4z"/></svg>"##
            }
            Self::Logout => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M10 3h9a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-9v-2h9V5h-9V3zm1.6 4.4L13 6l6 6-6 6-1.4-1.4 3.6-3.6H3v-2h12.2l-3.6-3.6z" transform="matrix(-1 0 0 1 24 0)"/></svg>"##
            }
            Self::Phone => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M8 1h8a2 2 0 0 1 2 2v18a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V3a2 2 0 0 1 2-2zm0 3v14h8V4H8zm4 15.2a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4z"/></svg>"##
            }
            Self::Minimize => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><rect x="1" y="5.5" width="10" height="1" fill="#fff"/></svg>"##
            }
            Self::Maximize => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><rect x="1.5" y="1.5" width="9" height="9" fill="none" stroke="#fff"/></svg>"##
            }
            Self::Close => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M1.5 1.5l9 9m0-9-9 9" stroke="#fff" stroke-width="1.1"/></svg>"##
            }
        }
    }
}

/// Paints `icon` filling `rect`, in `color`.
pub fn paint_icon(ui: &Ui, icon: Icon, rect: Rect, color: Color32) {
    Image::from_bytes(icon.uri(), icon.svg().as_bytes())
        .tint(color)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

/// `AVATAR_COLORS` and `colorFor` (dom.ts): the same seed gets the same color everywhere.
const AVATAR_COLORS: [Color32; 5] = [
    Color32::from_rgb(0x58, 0x65, 0xf2),
    Color32::from_rgb(0x3b, 0xa5, 0x5c),
    Color32::from_rgb(0xfa, 0xa6, 0x1a),
    Color32::from_rgb(0xeb, 0x45, 0x9f),
    Color32::from_rgb(0x74, 0x7f, 0x8d),
];

pub fn color_for(seed: &str) -> Color32 {
    let hash = seed.encode_utf16().fold(0u32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(u32::from(unit))
    });
    AVATAR_COLORS[hash as usize % AVATAR_COLORS.len()]
}

/// Two letters from a name (dom.ts's `initials`).
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let letters: String = match words.as_slice() {
        [] => "?".to_owned(),
        [only] => only.chars().take(2).collect(),
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    };
    letters.to_uppercase()
}

/// A round avatar: the Discord picture when there is one, colored initials otherwise.
pub fn paint_avatar(ui: &Ui, rect: Rect, name: &str, url: Option<&str>, seed: &str) {
    let radius = CornerRadius::same((rect.width() / 2.0).round() as u8);
    if let Some(url) = url {
        Image::from_uri(url.to_owned())
            .corner_radius(radius)
            .fit_to_exact_size(rect.size())
            .paint_at(ui, rect);
        return;
    }
    ui.painter().rect_filled(rect, radius, color_for(seed));
    let letter: String = initials(name).chars().take(1).collect();
    let size = (rect.width() * 0.45).round();
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        theme::font(size, Weight::Bold),
        Color32::WHITE,
    );
}

/// `.desk-live`: the small red "AO VIVO" badge. Returns its width.
pub fn paint_live_badge(ui: &Ui, right_center: Pos2, font_size: f32, padding: Vec2) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        "AO VIVO".to_owned(),
        theme::font(font_size, Weight::Bold),
        Color32::WHITE,
    );
    let size = galley.size() + padding * 2.0;
    let rect = Rect::from_min_size(
        pos2(right_center.x - size.x, right_center.y - size.y / 2.0),
        size,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), theme::RED);
    ui.painter()
        .galley(rect.min + padding, galley, Color32::WHITE);
    size.x
}

/// Text laid out on one line, cut with "…" when it is wider than `max_width`.
pub fn paint_text(
    ui: &Ui,
    pos: Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(1.0));
    let galley = ui.painter().layout_job(job);
    let rect = anchor.anchor_size(pos, galley.size());
    ui.painter().galley(rect.min, galley, color);
    rect
}

/// Wrapped, centred paragraph; returns its height.
pub fn paint_paragraph(
    ui: &Ui,
    top_center: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
    line_height: f32,
) -> f32 {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job.wrap.max_width = width;
    job.halign = egui::Align::Center;
    let galley = ui.painter().layout_job(job);
    let height = galley.size().y;
    ui.painter().galley(top_center, galley, color);
    height
}

/// A thin line under a 48px header (`box-shadow: 0 1px 0 rgba(0,0,0,.25)`).
pub fn paint_header_shadow(ui: &Ui, rect: Rect) {
    let y = rect.bottom() + 0.5;
    ui.painter().line_segment(
        [pos2(rect.left(), y), pos2(rect.right(), y)],
        Stroke::new(1.0, Color32::from_black_alpha(64)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_match_the_web_app() {
        assert_eq!(initials("ana maria"), "AM");
        assert_eq!(initials("bob"), "BO");
        assert_eq!(initials("   "), "?");
    }

    #[test]
    fn avatar_color_matches_dom_ts() {
        // "a" = 97 -> 97 % 5 = 2; "ab" = 97*31+98 = 3105 -> 0.
        assert_eq!(color_for("a"), AVATAR_COLORS[2]);
        assert_eq!(color_for("ab"), AVATAR_COLORS[0]);
    }
}
