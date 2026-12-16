//! First-run screen (loginScreen.ts): the login itself happens in the browser; this only
//! starts it and says how it went. "Entrar com código" takes a 6-digit code instead.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Margin, Pos2, Rect, Sense,
    Shadow, Stroke, TextEdit, Ui, pos2, vec2,
};

use super::chrome::janja_image;
use super::theme::{self, Weight};
use super::widgets::paint_paragraph;

const CARD_MAX_WIDTH: f32 = 440.0;
const CARD_PADDING: f32 = 32.0;
const CODE_INPUT_WIDTH: f32 = 171.0;
const CODE_DIGITS: usize = 6;

#[derive(Default)]
pub struct LoginForm {
    pub discord_waiting: bool,
    pub discord_error: String,
    pub code_open: bool,
    /// The field takes the keyboard once, right after it opens.
    pub focus_code: bool,
    pub code: String,
    pub code_busy: bool,
    pub code_error: String,
}

pub enum LoginAction {
    Discord,
    Cancel,
    Code(String),
}

/// The typed code without spaces, if it is 6 digits.
pub fn clean_code(typed: &str) -> Option<String> {
    let code: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    (code.len() == CODE_DIGITS && code.chars().all(|c| c.is_ascii_digit())).then_some(code)
}

/// A soft radial glow, as `.desk-login`'s two radial gradients.
fn paint_glow(ui: &Ui, center: Pos2, radius: f32, rgb: [u8; 3], alpha: f32) {
    const RINGS: usize = 28;
    for ring in 0..RINGS {
        let fraction = 1.0 - ring as f32 / RINGS as f32;
        let step = alpha / RINGS as f32;
        let color = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (step * 255.0) as u8);
        ui.painter().circle_filled(center, radius * fraction, color);
    }
}

fn paint_background(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, 0.0, theme::BG_DEEP);
    let (w, h) = (rect.width(), rect.height());
    let first = rect.min + vec2(0.2 * w, 0.15 * h);
    paint_glow(
        ui,
        first,
        0.45 * (0.8 * w).hypot(0.85 * h),
        [88, 101, 242],
        0.28,
    );
    let second = rect.min + vec2(0.85 * w, 0.9 * h);
    paint_glow(
        ui,
        second,
        0.40 * (0.85 * w).hypot(0.9 * h),
        [235, 69, 159],
        0.16,
    );
}

/// `.desk-login-btn` / `.desk-btn-primary`: a filled button drawn by hand.
fn filled_button(
    ui: &mut Ui,
    width: f32,
    height: f32,
    label: &str,
    size: f32,
    enabled: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let fill = if enabled && response.hovered() {
        theme::BLURPLE_HOVER
    } else {
        theme::BLURPLE
    };
    let fill = if enabled {
        fill
    } else {
        fill.gamma_multiply(0.75)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::font(size, Weight::Semibold),
        Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.75 }),
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && response.clicked()
}

/// `.desk-login-cancel`: quiet text that underlines on hover.
fn link_button(ui: &mut Ui, label: &str) -> bool {
    let font = theme::font(13.0, Weight::Regular);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, theme::TEXT_MUTED);
    let size = galley.size() + vec2(16.0, 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let color = if response.hovered() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let text_rect = Rect::from_center_size(rect.center(), galley.size());
    ui.painter().galley(text_rect.min, galley, color);
    if response.hovered() {
        let y = text_rect.bottom() - 1.0;
        ui.painter().line_segment(
            [pos2(text_rect.left(), y), pos2(text_rect.right(), y)],
            Stroke::new(1.0, color),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn paragraph(ui: &mut Ui, text: &str, size: f32, color: Color32, line_height: f32) {
    let width = ui.available_width();
    let top = ui.cursor().min;
    let height = paint_paragraph(
        ui,
        pos2(top.x + width / 2.0, top.y),
        text,
        theme::font(size, Weight::Regular),
        color,
        width,
        line_height,
    );
    ui.allocate_exact_size(vec2(width, height), Sense::hover());
}

/// `.desk-login-error`: keeps its line even when empty, so nothing jumps.
fn error_line(ui: &mut Ui, message: &str) {
    ui.add_space(12.0);
    if message.is_empty() {
        ui.add_space(18.0);
    } else {
        paragraph(ui, message, 13.0, theme::ERROR, 18.0);
    }
}

fn code_input(ui: &mut Ui, code: &mut String) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(CODE_INPUT_WIDTH, 40.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        theme::BG_DEEP,
        Stroke::new(1.0, Color32::from_white_alpha(36)),
        egui::StrokeKind::Inside,
    );
    let field = TextEdit::singleline(code)
        .frame(egui::Frame::NONE)
        .hint_text("000 000")
        .char_limit(7)
        .align(Align2::CENTER_CENTER)
        .margin(Margin::symmetric(10, 8))
        .font(FontId::new(18.0, FontFamily::Monospace));
    let response = ui.put(rect, field);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(7),
            Stroke::new(2.0, theme::BLURPLE),
            egui::StrokeKind::Outside,
        );
    }
    response
}

fn code_login(ui: &mut Ui, form: &mut LoginForm, ready: bool) -> Option<LoginAction> {
    ui.add_space(14.0);
    let line_y = ui.cursor().min.y;
    let line = ui.max_rect();
    ui.painter().line_segment(
        [pos2(line.left(), line_y), pos2(line.right(), line_y)],
        Stroke::new(1.0, Color32::from_white_alpha(20)),
    );
    ui.add_space(12.0);
    if !form.code_open {
        if link_button(ui, "Entrar com código") {
            form.code_open = true;
            form.focus_code = true;
        }
        return None;
    }
    paragraph(
        ui,
        "Na atividade do Discord ou no app do celular, toque no ícone de celular, gere um código e digite aqui:",
        12.0,
        theme::TEXT_DIM,
        16.0,
    );
    ui.add_space(10.0);
    let mut action = None;
    let row_width = CODE_INPUT_WIDTH + 8.0 + 80.0;
    ui.allocate_ui_with_layout(
        vec2(row_width, 40.0),
        egui::Layout::left_to_right(Align::Center),
        |ui| {
            let input = code_input(ui, &mut form.code);
            if std::mem::take(&mut form.focus_code) {
                input.request_focus();
            }
            ui.add_space(8.0);
            let enabled = ready && !form.code_busy;
            let submitted = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if filled_button(ui, 80.0, 38.0, "Entrar", 14.0, enabled) || (submitted && enabled) {
                match clean_code(&form.code) {
                    Some(code) => action = Some(LoginAction::Code(code)),
                    None => form.code_error = "O código tem 6 números.".to_owned(),
                }
            }
        },
    );
    error_line(ui, &form.code_error);
    action
}

fn card(ui: &mut Ui, form: &mut LoginForm, ready: bool) -> Option<LoginAction> {
    let mut action = None;
    ui.vertical_centered(|ui| {
        let mark = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover()).0;
        janja_image()
            .corner_radius(14)
            .fit_to_exact_size(mark.size())
            .paint_at(ui, mark);
        ui.add_space(20.0);
        ui.label(
            egui::RichText::new("Bem-vindo à Janja")
                .font(theme::font(24.0, Weight::Bold))
                .color(theme::TEXT),
        );
        ui.add_space(8.0);
        paragraph(
            ui,
            "Entre com sua conta do Discord para assistir e transmitir lives no seu canal de voz.",
            14.0,
            theme::TEXT_MUTED,
            20.0,
        );
        ui.add_space(24.0);
        let label = if form.discord_waiting {
            "Continue no navegador…"
        } else {
            "Entrar com Discord"
        };
        let width = ui.available_width();
        if filled_button(ui, width, 44.0, label, 16.0, ready && !form.discord_waiting) {
            action = Some(LoginAction::Discord);
        }
        if form.discord_waiting {
            ui.add_space(10.0);
            if link_button(ui, "Cancelar e tentar de novo") {
                action = Some(LoginAction::Cancel);
            }
        }
        error_line(ui, &form.discord_error);
        if let Some(code) = code_login(ui, form, ready) {
            action = Some(code);
        }
        ui.add_space(8.0);
        paragraph(
            ui,
            "O login abre no seu navegador e você volta para cá em seguida.",
            12.0,
            theme::TEXT_DIM,
            16.0,
        );
    });
    action
}

/// Draws the whole screen into `rect`; `ready` is false until the relay is picked.
pub fn show(ui: &mut Ui, rect: Rect, form: &mut LoginForm, ready: bool) -> Option<LoginAction> {
    paint_background(ui, rect);
    let width = CARD_MAX_WIDTH.min(rect.width() - 32.0);
    // The card is centred on the height it had last frame.
    let height_id = ui.scope_id().with("login-card-height");
    let height: f32 = ui
        .ctx()
        .data(|data| data.get_temp(height_id))
        .unwrap_or(420.0);
    let top = (rect.center().y - height / 2.0).max(rect.top() + 16.0);
    let area = Rect::from_min_size(
        pos2(rect.center().x - width / 2.0, top),
        vec2(width, height),
    );

    let mut action = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    let shown = egui::Frame::new()
        .fill(theme::BG_MAIN)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(CARD_PADDING as i8))
        .shadow(Shadow {
            offset: [0, 24],
            blur: 60,
            spread: 0,
            color: Color32::from_black_alpha(115),
        })
        .show(&mut child, |ui| {
            ui.set_width(width - CARD_PADDING * 2.0);
            action = card(ui, form, ready);
        });
    let measured = shown.response.rect.height();
    if (measured - height).abs() > 0.5 {
        ui.ctx()
            .data_mut(|data| data.insert_temp(height_id, measured));
        ui.ctx().request_repaint();
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_six_digits_with_spaces_allowed() {
        assert_eq!(clean_code("123 456"), Some("123456".to_owned()));
        assert_eq!(clean_code(" 123456 "), Some("123456".to_owned()));
        assert_eq!(clean_code("12345"), None);
        assert_eq!(clean_code("12a456"), None);
    }
}
