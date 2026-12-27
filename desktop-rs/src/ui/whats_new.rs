//! "Novidades": shown once after an update, over the app, with what changed. It keeps the
//! last version it showed (or skipped) in `whats_new.json`. A fresh install has nothing
//! to compare with and shows nothing; replacing the Electron app counts as an update.
//! Every release adds its notes here; skipping versions shows what all of them brought.

use std::path::PathBuf;

use eframe::egui::{self, Rect, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::dialog::{self, ButtonKind};
use super::theme;
use crate::update::VERSION;

const WIDTH: f32 = 440.0;
const LINE_HEIGHT: f32 = 20.0;
const ITEM_GAP: f32 = 8.0;
const BULLET_WIDTH: f32 = 16.0;
const CLOSE: &str = "Entendi";

/// What each version brought, newest first.
const NOTES: &[Notes] = &[
    Notes {
        version: "1.0.16",
        title: "Novidades da Janja 1.0.16",
        intro: "O que mudou:",
        items: &["Pequenos ajustes internos."],
    },
    Notes {
        version: "1.0.15",
        title: "Novidades da Janja 1.0.15",
        intro: "O que mudou:",
        items: &["Agora o X de sair da live vem dentro de um círculo."],
    },
    Notes {
        version: "1.0.14",
        title: "Novidades da Janja 1.0.14",
        intro: "O que mudou:",
        items: &["O botão de sair da live agora é um X, mais fácil de reconhecer."],
    },
    Notes {
        version: "1.0.13",
        title: "Novidades da Janja 1.0.13",
        intro: "O que mudou:",
        items: &[
            "Cada live volta com o som do jeito que você deixou: se ficou muda, entra muda de novo; se baixou o volume, ele continua baixo.",
            "O botão ao lado do celular, embaixo da barra lateral, agora sai da live que você está vendo ou da sala de voz da Janja.",
            "\"Sair da conta\" mudou de lugar: clique na sua foto para ver.",
            "No botão de atualizações, \"Histórico de atualizações\" mostra o que cada versão da Janja trouxe.",
        ],
    },
    Notes {
        version: "1.0.12",
        title: "Novidades da Janja 1.0.12",
        intro: "O que mudou:",
        items: &[
            "Controle remoto mais rápido: enquanto você controla o PC de alguém, a live chega mais perto do tempo real e o mouse responde antes.",
        ],
    },
    Notes {
        version: "1.0.11",
        title: "Novidades da Janja 1.0.11",
        intro: "O que mudou:",
        items: &["Melhorias por dentro da Janja, para ela ficar mais estável."],
    },
    Notes {
        version: "1.0.10",
        title: "Novidades da Janja 1.0.10",
        intro: "O que mudou:",
        items: &[
            "Controle remoto: quem transmite pode deixar alguém que está assistindo mexer no PC. Abra \"Na sala\" e clique em \"Dar controle\" ao lado do nome.",
            "Uma barra vermelha mostra quem está no controle. \"Tomar de volta\", \"Tirar controle\" ou Ctrl+Alt+Esc encerram na hora.",
            "Quem recebe o controle só mexe na janela ou tela que está sendo transmitida, e pode soltar quando quiser.",
        ],
    },
    Notes {
        version: "1.0.9",
        title: "Novidades da Janja 1.0.9",
        intro: "O que mudou:",
        items: &[
            "A Janja acha seu canal do Discord bem mais rápido: se a busca falhar, ela tenta de novo em segundos em vez de esperar 15.",
            "Entrou no canal e voltou para a Janja? Ela confere na hora em vez de mostrar o que tinha visto antes.",
        ],
    },
    Notes {
        version: "1.0.8",
        title: "Novidades da Janja 1.0.8",
        intro: "O que mudou:",
        items: &[
            "Compactar vídeo: escolha o formato de saída entre MP4 (H.264), MP4 (H.265) ou WMV.",
            "Vídeo longo demais para 20 MB agora vai na compactação máxima, e a página diz até quanto cortar para caber no Discord.",
        ],
    },
    Notes {
        version: "1.0.7",
        title: "Novidades da Janja 1.0.7",
        intro: "O que mudou:",
        items: &[
            "Nova página Compactar vídeo, no botão verde da barra de servidores: deixa qualquer vídeo com até 20 MB para mandar no Discord.",
            "Antes de compactar, ela mostra o tamanho atual, quanto vai ficar e quanto de qualidade precisa sair para caber.",
            "O vídeo original fica intacto: a cópia sai em MP4 na mesma pasta.",
        ],
    },
    Notes {
        version: "1.0.6",
        title: "Novidades da Janja 1.0.6",
        intro: "O que mudou:",
        items: &[
            "Transmitindo o LoL, a voz do chat da partida entra na live junto com o som do jogo.",
        ],
    },
    Notes {
        version: "1.0.5",
        title: "Novidades da Janja 1.0.5",
        intro: "O que mudou:",
        items: &[
            "Picture-in-picture: o botão novo no player leva a live pra uma janelinha sempre no topo, que você arrasta e redimensiona.",
            "Várias lives ao mesmo tempo: passe o mouse em quem está ao vivo e clique no +. Até 4 lives em grade, cada uma com seu volume e um X pra fechar.",
        ],
    },
    Notes {
        version: "1.0.4",
        title: "Novidades da Janja 1.0.4",
        intro: "O que mudou:",
        items: &[
            "Quem trocou a foto no Discord aparece com a inicial colorida, no lugar do aviso vermelho.",
        ],
    },
    Notes {
        version: "1.0.3",
        title: "Novidades da Janja 1.0.3",
        intro: "O que mudou desde a 1.0:",
        items: &[
            "Assistindo uma live, o botão Sons silencia um app (o Spotify de quem transmite, por exemplo) só pra você; os outros continuam ouvindo.",
            "No Windows 10, a borda amarela não aparece mais na live, nem transmitindo a tela, nem uma janela.",
            "A tela cheia ocupa a tela toda, sem a faixa preta embaixo, e volta ao tamanho certo ao sair.",
        ],
    },
    Notes {
        version: "1.0.0",
        title: "Novidades da Janja 1.0",
        intro: "A Janja foi refeita do zero. Por fora é o mesmo app; por dentro, ficou bem mais leve:",
        items: &[
            "Ocupa 27 MB no PC, contra 373 MB antes, e abre na metade do tempo.",
            "Assistir uma live gasta metade do processador: o vídeo agora é decodificado e desenhado pela placa de vídeo.",
            "O som da live chega com menos atraso.",
            "Roda num processo só, no lugar de cinco, e usa menos memória.",
            "Seu login e as configurações do LoL vieram junto.",
            "Na voz, prefira fone: o cancelamento de eco ainda não chegou nesta versão.",
        ],
    },
];

struct Notes {
    version: &'static str,
    title: &'static str,
    intro: &'static str,
    items: &'static [&'static str],
}

#[derive(Default, Serialize, Deserialize)]
struct Seen {
    seen: Option<String>,
}

/// What the dialog shows: one version's notes, or several versions' put together.
#[derive(Debug)]
struct Shown {
    title: &'static str,
    intro: &'static str,
    items: Vec<&'static str>,
}

pub struct WhatsNew {
    shown: Shown,
    path: PathBuf,
}

/// The notes this start is the first to see, oldest first: after an update, those newer
/// than the version last seen; after replacing the Electron app (which kept no record),
/// all of them, introduced by the first (the rewrite).
fn should_show(seen: Option<&str>, came_from_electron: bool) -> Option<Shown> {
    let pending: Vec<&'static Notes> = NOTES
        .iter()
        .rev()
        .filter(|notes| match seen {
            Some(seen) => older(seen, notes.version),
            None => came_from_electron,
        })
        .collect();
    let lead = if seen.is_none() {
        pending.first()?
    } else {
        pending.last()?
    };
    Some(Shown {
        title: lead.title,
        intro: lead.intro,
        items: pending
            .iter()
            .flat_map(|notes| notes.items.iter().copied())
            .collect(),
    })
}

fn older(seen: &str, version: &str) -> bool {
    match (
        semver::Version::parse(seen),
        semver::Version::parse(version),
    ) {
        (Ok(seen), Ok(version)) => seen < version,
        _ => false,
    }
}

impl WhatsNew {
    /// Decides at startup; whatever it decides, this version counts as seen from now on
    /// unless the dialog is still to be shown (then it counts once it closes).
    pub fn at_start(path: PathBuf, came_from_electron: bool) -> Option<Self> {
        let seen: Seen = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        match should_show(seen.seen.as_deref(), came_from_electron) {
            Some(shown) => Some(Self { shown, path }),
            None => {
                remember(&path);
                None
            }
        }
    }

    /// Draws the dialog over `area`; true once it closed (and is remembered).
    pub fn show(&self, ctx: &egui::Context, area: Rect) -> bool {
        let notes = &self.shown;
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let (pressed, backdrop) = dialog::show_modal(ctx, "whats-new", area, |ui| {
            let width = WIDTH.min(area.width() - 2.0 * dialog::BACKDROP_PADDING);
            let text_width = width - 2.0 * dialog::HEAD_PADDING_X - BULLET_WIDTH;
            let items: Vec<_> = notes
                .items
                .iter()
                .map(|item| dialog::wrapped(ui, item, 14.0, theme::TEXT, text_width, LINE_HEIGHT))
                .collect();
            let intro_height = dialog::wrapped(
                ui,
                notes.intro,
                14.0,
                theme::TEXT_MUTED,
                width - 2.0 * dialog::HEAD_PADDING_X,
                LINE_HEIGHT,
            )
            .size()
            .y;
            let head_height = 18.0 + 24.0 + 4.0 + intro_height + 12.0;
            let list_height: f32 = items.iter().map(|item| item.size().y + ITEM_GAP).sum();
            let height = head_height + list_height + 12.0 + dialog::FOOT_HEIGHT;
            let rect = Rect::from_center_size(area.center(), vec2(width, height));
            dialog::paint_box(ui, rect);
            dialog::claim(ui, rect, "whats-new");
            dialog::paint_head(ui, rect.min, width, notes.title, notes.intro);

            let left = rect.left() + dialog::HEAD_PADDING_X;
            let mut top = rect.top() + head_height;
            for item in items {
                ui.painter().text(
                    pos2(left + 4.0, top + LINE_HEIGHT / 2.0),
                    egui::Align2::LEFT_CENTER,
                    "•",
                    theme::font(14.0, theme::Weight::Bold),
                    theme::BLURPLE,
                );
                let item_height = item.size().y;
                ui.painter()
                    .galley(pos2(left + BULLET_WIDTH, top), item, theme::TEXT);
                top += item_height + ITEM_GAP;
            }

            let foot = Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - dialog::FOOT_HEIGHT),
                rect.max,
            );
            let row = dialog::paint_foot(ui, foot);
            let button_width = dialog::button_width(ui, CLOSE);
            let button = Rect::from_min_size(
                pos2(row.right() - button_width, row.top()),
                vec2(button_width, dialog::BUTTON_HEIGHT),
            );
            dialog::button(ui, button, CLOSE, ButtonKind::Primary, true)
        });
        let closed = pressed || backdrop || escape;
        if closed {
            remember(&self.path);
        }
        closed
    }
}

const HISTORY_TITLE: &str = "Histórico de atualizações";
const HISTORY_SUB: &str = "O que cada versão da Janja trouxe, da mais nova para a mais antiga.";
const HISTORY_MAX_HEIGHT: f32 = 560.0;
const HEADING_HEIGHT: f32 = 22.0;
const VERSION_GAP: f32 = 16.0;

/// One version in "Histórico de atualizações".
#[derive(Debug, PartialEq)]
struct HistoryEntry {
    heading: String,
    items: &'static [&'static str],
}

/// Every version's notes, newest first, the running one marked.
fn history() -> Vec<HistoryEntry> {
    NOTES
        .iter()
        .map(|notes| HistoryEntry {
            heading: if notes.version == VERSION {
                format!("Versão {} (a sua)", notes.version)
            } else {
                format!("Versão {}", notes.version)
            },
            items: notes.items,
        })
        .collect()
}

/// "Histórico de atualizações" over `area`, scrolling when it doesn't fit; true once closed.
pub fn show_history(ctx: &egui::Context, area: Rect) -> bool {
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let (pressed, backdrop) = dialog::show_modal(ctx, "update-history", area, |ui| {
        let width = WIDTH.min(area.width() - 2.0 * dialog::BACKDROP_PADDING);
        let height = HISTORY_MAX_HEIGHT.min(area.height() - 2.0 * dialog::BACKDROP_PADDING);
        let rect = Rect::from_center_size(area.center(), vec2(width, height));
        dialog::paint_box(ui, rect);
        dialog::claim(ui, rect, "update-history");
        // The layer must cover the box, or the wheel goes to the page under it.
        ui.expand_to_include_rect(rect);
        let head = dialog::paint_head(ui, rect.min, width, HISTORY_TITLE, HISTORY_SUB);
        let foot = Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - dialog::FOOT_HEIGHT),
            rect.max,
        );
        let body = Rect::from_min_max(
            pos2(rect.left() + dialog::HEAD_PADDING_X, rect.top() + head),
            pos2(
                rect.right() - dialog::HEAD_PADDING_X / 2.0,
                foot.top() - 8.0,
            ),
        );
        let mut list = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::vertical()
            .id_salt("update-history-list")
            .max_height(body.height())
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                paint_history(ui, body.width() - dialog::HEAD_PADDING_X / 2.0);
            });
        let row = dialog::paint_foot(ui, foot);
        let button_width = dialog::button_width(ui, CLOSE);
        let button = Rect::from_min_size(
            pos2(row.right() - button_width, row.top()),
            vec2(button_width, dialog::BUTTON_HEIGHT),
        );
        dialog::button(ui, button, CLOSE, ButtonKind::Primary, true)
    });
    pressed || backdrop || escape
}

/// Each version's heading and bullets, laid out down the scroll area.
fn paint_history(ui: &mut egui::Ui, width: f32) {
    let text_width = width - BULLET_WIDTH;
    for (index, entry) in history().iter().enumerate() {
        if index > 0 {
            ui.add_space(VERSION_GAP);
        }
        let (heading, _) =
            ui.allocate_exact_size(vec2(width, HEADING_HEIGHT), egui::Sense::hover());
        ui.painter().text(
            pos2(heading.left(), heading.center().y),
            egui::Align2::LEFT_CENTER,
            &entry.heading,
            theme::font(15.0, theme::Weight::Bold),
            theme::TEXT,
        );
        ui.add_space(4.0);
        for item in entry.items {
            let galley =
                dialog::wrapped(ui, item, 14.0, theme::TEXT_MUTED, text_width, LINE_HEIGHT);
            let (row, _) =
                ui.allocate_exact_size(vec2(width, galley.size().y), egui::Sense::hover());
            ui.painter().text(
                pos2(row.left() + 4.0, row.top() + LINE_HEIGHT / 2.0),
                egui::Align2::LEFT_CENTER,
                "•",
                theme::font(14.0, theme::Weight::Bold),
                theme::BLURPLE,
            );
            ui.painter().galley(
                pos2(row.left() + BULLET_WIDTH, row.top()),
                galley,
                theme::TEXT_MUTED,
            );
            ui.add_space(ITEM_GAP / 2.0);
        }
    }
}

fn remember(path: &PathBuf) {
    let seen = Seen {
        seen: Some(VERSION.to_owned()),
    };
    let written = serde_json::to_vec(&seen)
        .map_err(anyhow::Error::from)
        .and_then(|bytes| Ok(std::fs::write(path, bytes)?));
    if let Err(error) = written {
        eprintln!("janja: não deu para guardar as novidades vistas: {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_install_shows_nothing() {
        assert!(should_show(None, false).is_none());
    }

    #[test]
    fn coming_from_the_electron_app_shows_every_note_led_by_the_rewrite() {
        let shown = should_show(None, true).expect("notes");
        assert_eq!(shown.title, "Novidades da Janja 1.0");
        let all: usize = NOTES.iter().map(|notes| notes.items.len()).sum();
        assert_eq!(shown.items.len(), all);
        assert_eq!(shown.items[0], NOTES.last().expect("notes").items[0]);
    }

    #[test]
    fn an_update_shows_them_once() {
        assert!(should_show(Some("0.17.0"), false).is_some());
        assert!(should_show(Some(NOTES[0].version), false).is_none());
    }

    #[test]
    fn an_update_shows_only_the_versions_not_seen_yet() {
        let shown = should_show(Some(NOTES[1].version), false).expect("notes");
        assert_eq!(shown.title, NOTES[0].title);
        assert_eq!(shown.items, NOTES[0].items);

        // Skipping versions shows what each brought, oldest first, under the newest title.
        let skipped = should_show(Some(NOTES[2].version), false).expect("notes");
        assert_eq!(skipped.title, NOTES[0].title);
        let both: Vec<&str> = NOTES[1]
            .items
            .iter()
            .chain(NOTES[0].items)
            .copied()
            .collect();
        assert_eq!(skipped.items, both);
    }

    #[test]
    fn the_running_version_seen_shows_nothing() {
        assert!(should_show(Some(VERSION), false).is_none());
        assert!(should_show(Some(VERSION), true).is_none());
    }

    #[test]
    fn the_history_lists_every_version_newest_first() {
        let history = history();
        assert_eq!(history.len(), NOTES.len());
        for (entry, notes) in history.iter().zip(NOTES) {
            assert!(entry.heading.contains(notes.version));
            assert_eq!(entry.items, notes.items);
        }
    }

    #[test]
    fn the_history_marks_the_running_version() {
        let history = history();
        assert_eq!(history[0].heading, format!("Versão {VERSION} (a sua)"));
        assert_eq!(history[1].heading, format!("Versão {}", NOTES[1].version));
    }

    #[test]
    fn every_release_has_notes() {
        assert_eq!(
            NOTES[0].version, VERSION,
            "add this version's notes to NOTES"
        );
    }
}
