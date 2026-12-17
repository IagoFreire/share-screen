//! "Conectar celular" (pairDialog.ts + pairCodeView.ts): a 6-digit code the phone app,
//! or another Janja on a PC, takes instead of a Discord login, for this same account.
//! A code works once, for a few minutes; "Gerar outro" asks for a new one.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, CornerRadius, Rect, Stroke, pos2, vec2};
use tokio::runtime::Handle;

use super::dialog::{self, ButtonKind};
use super::theme::{self, Weight};
use crate::auth::Login;
use crate::server::{PairCode, Server};

const WIDTH: f32 = 440.0;
const TICK: Duration = Duration::from_secs(1);
const CODE_SIZE: f32 = 40.0;
const AGAIN: &str = "Gerar outro";

enum State {
    Loading,
    Ready(PairCode),
    Failed,
}

pub struct PairDialog {
    state: Arc<Mutex<State>>,
    runtime: Handle,
    server: Server,
    login: Login,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// "4:59", as the countdown says it.
pub fn time_left(ms: i64) -> String {
    let seconds = (ms.max(0) + 999) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// "123 456".
pub fn spaced(code: &str) -> String {
    let split = code.len().min(3);
    format!("{} {}", &code[..split], &code[split..])
}

impl PairDialog {
    pub fn open(runtime: Handle, server: Server, login: Login, ctx: &egui::Context) -> Self {
        let dialog = Self {
            state: Arc::new(Mutex::new(State::Loading)),
            runtime,
            server,
            login,
        };
        dialog.load(ctx);
        dialog
    }

    fn set(&self, next: State) {
        if let Ok(mut state) = self.state.lock() {
            *state = next;
        }
    }

    fn load(&self, ctx: &egui::Context) {
        self.set(State::Loading);
        let (state, server, login, ctx) = (
            Arc::clone(&self.state),
            self.server.clone(),
            self.login.clone(),
            ctx.clone(),
        );
        self.runtime.spawn(async move {
            let next = match server.pair_code(&login).await {
                Ok(code) => State::Ready(code),
                Err(error) => {
                    eprintln!("Asking for a pairing code failed: {error:#}");
                    State::Failed
                }
            };
            if let Ok(mut shown) = state.lock() {
                *shown = next;
            }
            ctx.request_repaint();
        });
    }

    /// The code, the line under it, and whether "Gerar outro" shows.
    fn view(&self) -> (String, bool, String, bool) {
        let Ok(state) = self.state.lock() else {
            return (String::new(), false, String::new(), false);
        };
        match &*state {
            State::Loading => ("··· ···".into(), false, "Gerando o código…".into(), false),
            State::Failed => (
                "··· ···".into(),
                false,
                "Não deu para gerar o código. Tente de novo.".into(),
                true,
            ),
            State::Ready(pair) => {
                let left = pair.expires_at - now_ms();
                if left > 0 {
                    let status = format!("Vale por {} e só uma vez.", time_left(left));
                    (spaced(&pair.code), false, status, false)
                } else {
                    (spaced(&pair.code), true, "Esse código venceu.".into(), true)
                }
            }
        }
    }

    /// Draws the dialog over `area`; true once it should close.
    pub fn show(&mut self, ctx: &egui::Context, area: Rect) -> bool {
        ctx.request_repaint_after(TICK);
        let (code, expired, status, again) = self.view();
        let sub = format!(
            "No celular, abra {}/mobile, toque em \"Entrar com código\" e digite:",
            self.server.host()
        );
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let ((close, regenerate), backdrop) = dialog::show_modal(ctx, "pair", area, |ui| {
            let width = WIDTH.min(area.width() - 2.0 * dialog::BACKDROP_PADDING);
            let text_width = width - 2.0 * dialog::HEAD_PADDING_X;
            let sub_height = dialog::wrapped(ui, &sub, 14.0, theme::TEXT_MUTED, text_width, 20.0)
                .size()
                .y;
            let head_height = 18.0 + 24.0 + 4.0 + sub_height + 12.0;
            let code_galley = code_galley(ui, &code, expired);
            let code_box = code_galley.size() + vec2(44.0, 24.0);
            let status_height = 18.0;
            let again_height = if again {
                8.0 + dialog::BUTTON_HEIGHT
            } else {
                0.0
            };
            let body_height = 8.0 + code_box.y + 8.0 + status_height + again_height + 22.0;
            let height = head_height + body_height + dialog::FOOT_HEIGHT;
            let rect = Rect::from_center_size(area.center(), vec2(width, height));
            dialog::paint_box(ui, rect);
            dialog::claim(ui, rect, "pair");
            dialog::paint_head(ui, rect.min, width, "Conectar celular", &sub);

            let mut top = rect.top() + head_height + 8.0;
            let boxed =
                Rect::from_center_size(pos2(rect.center().x, top + code_box.y / 2.0), code_box);
            ui.painter()
                .rect_filled(boxed, CornerRadius::same(8), Color32::from_black_alpha(77));
            ui.painter().galley(
                boxed.center() - code_galley.size() / 2.0,
                code_galley,
                theme::TEXT,
            );
            top = boxed.bottom() + 8.0;
            ui.painter().text(
                pos2(rect.center().x, top + status_height / 2.0),
                egui::Align2::CENTER_CENTER,
                &status,
                theme::font(13.0, Weight::Regular),
                theme::TEXT.gamma_multiply(0.7),
            );
            top += status_height;
            let mut regenerate = false;
            if again {
                let button_width = dialog::button_width(ui, AGAIN);
                let button = Rect::from_center_size(
                    pos2(rect.center().x, top + 8.0 + dialog::BUTTON_HEIGHT / 2.0),
                    vec2(button_width, dialog::BUTTON_HEIGHT),
                );
                regenerate = dialog::button(ui, button, AGAIN, ButtonKind::Ghost, true);
            }

            let foot = Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - dialog::FOOT_HEIGHT),
                rect.max,
            );
            let row = dialog::paint_foot(ui, foot);
            let close_width = dialog::button_width(ui, "Fechar");
            let close = Rect::from_min_size(
                pos2(row.right() - close_width, row.top()),
                vec2(close_width, dialog::BUTTON_HEIGHT),
            );
            let closed = dialog::button(ui, close, "Fechar", ButtonKind::Primary, true);
            (closed, regenerate)
        });
        if regenerate {
            self.load(ctx);
        }
        close || backdrop || escape
    }
}

/// `.pair-code`: 40px bold, spaced out, struck through once it expired.
fn code_galley(ui: &egui::Ui, code: &str, expired: bool) -> Arc<egui::Galley> {
    let color = if expired {
        theme::TEXT.gamma_multiply(0.5)
    } else {
        theme::TEXT
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        code,
        0.0,
        egui::TextFormat {
            font_id: theme::font(CODE_SIZE, Weight::Bold),
            color,
            extra_letter_spacing: CODE_SIZE * 0.12,
            strikethrough: if expired {
                Stroke::new(2.0, color)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        },
    );
    ui.painter().layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_code_and_the_time_left_like_the_app() {
        assert_eq!(spaced("123456"), "123 456");
        assert_eq!(time_left(299_001), "5:00");
        assert_eq!(time_left(61_000), "1:01");
        assert_eq!(time_left(-5), "0:00");
    }
}
