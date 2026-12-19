//! Which live is being watched, and what the player says about it (watchView.ts with
//! `skipOwnBroadcast`, as the desktop app mounts it): the relay's join never picks, the
//! player picks someone else's live by itself, and your own only plays when you open it.
//!
//! Every change returns the control messages it needs sent; nothing here does I/O.

use serde_json::{Value, json};

use crate::relay::StreamInfo;

pub fn is_own(stream: &StreamInfo, user_id: &str) -> bool {
    !user_id.is_empty() && stream.presenter_id.as_deref() == Some(user_id)
}

/// `autoWatchSlot` (ui/streamChoice.ts).
pub fn auto_watch_slot(
    streams: &[StreamInfo],
    preferred: Option<u8>,
    user_id: &str,
    has_left: bool,
    own_picked: bool,
) -> Option<u8> {
    if has_left {
        return None;
    }
    if own_picked && streams.iter().any(|s| Some(s.slot) == preferred) {
        return preferred;
    }
    let watchable: Vec<&StreamInfo> = streams.iter().filter(|s| !is_own(s, user_id)).collect();
    watchable
        .iter()
        .find(|s| Some(s.slot) == preferred)
        .or(watchable.first())
        .map(|s| s.slot)
}

/// The placeholder over the player when there is no picture to show.
#[derive(Debug, PartialEq)]
pub struct Idle {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub button: Option<IdleButton>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum IdleButton {
    /// "Retomar aqui": take the live back from another window.
    Resume,
    /// "Voltar a assistir" / "Assistir".
    Rewatch { label: &'static str },
}

impl IdleButton {
    pub fn label(self) -> &'static str {
        match self {
            Self::Resume => "Retomar aqui",
            Self::Rewatch { label } => label,
        }
    }
}

#[derive(Default)]
pub struct Watch {
    pub(super) user_id: String,
    pub streams: Vec<StreamInfo>,
    pub selected: Option<u8>,
    has_left: bool,
    last_left: Option<u8>,
    own_picked: bool,
    /// A live picked in another room, selected once that room is joined.
    pending: Option<u8>,
    pub viewer_count: u32,
    pub is_admin: bool,
    pub paused_here: bool,
    pub video_disabled: bool,
    /// An extra live in the grid: it stays on its one live and never picks another.
    pinned: bool,
    /// That one live ended (or isn't there any more): its tile closes.
    ended: bool,
}

fn select(slot: Option<u8>, preview: bool) -> Value {
    if preview {
        json!({"kind": "select-stream", "slot": slot, "preview": true})
    } else {
        json!({"kind": "select-stream", "slot": slot})
    }
}

pub fn request_keyframe() -> Value {
    json!({"kind": "request-keyframe"})
}

impl Watch {
    pub fn new(user_id: &str) -> Self {
        Self {
            user_id: user_id.to_owned(),
            ..Self::default()
        }
    }

    /// An extra live in the grid, on `slot` once its room is joined.
    pub fn pinned(user_id: &str, slot: u8, own: bool) -> Self {
        Self {
            user_id: user_id.to_owned(),
            pending: Some(slot),
            own_picked: own,
            pinned: true,
            ..Self::default()
        }
    }

    /// A pinned live that is over: nothing will show here again.
    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn current(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| Some(s.slot) == self.selected)
    }

    pub fn is_watching(&self) -> bool {
        self.current().is_some()
    }

    pub fn is_self(&self) -> bool {
        self.current().is_some_and(|s| is_own(s, &self.user_id))
    }

    fn has_presenter(&self) -> bool {
        !self.streams.is_empty()
    }

    fn select_message(&self, slot: Option<u8>) -> Value {
        let own = self
            .streams
            .iter()
            .any(|s| Some(s.slot) == slot && is_own(s, &self.user_id));
        select(slot, self.own_picked && own)
    }

    fn auto(&self, preferred: Option<u8>) -> Option<u8> {
        auto_watch_slot(
            &self.streams,
            preferred,
            &self.user_id,
            self.has_left,
            self.own_picked,
        )
    }

    /// What "Voltar a assistir" goes back to.
    fn rewatch_slot(&self) -> Option<u8> {
        auto_watch_slot(&self.streams, self.last_left, &self.user_id, false, false)
    }

    /// `settleJoinedSelection`: a join always starts on nothing (watchNothing).
    pub fn joined(
        &mut self,
        is_admin: bool,
        viewer_count: u32,
        streams: Vec<StreamInfo>,
    ) -> Vec<Value> {
        let previous = self.selected;
        let hop = self.pending.take();
        self.paused_here = false;
        self.is_admin = is_admin;
        self.viewer_count = viewer_count;
        self.streams = streams;
        self.selected = None;
        let wanted = if self.pinned {
            let kept = hop
                .or(previous)
                .filter(|slot| self.streams.iter().any(|s| s.slot == *slot));
            self.ended = kept.is_none();
            kept
        } else {
            self.auto(hop.or(previous))
        };
        let mut messages = Vec::new();
        if wanted.is_some() {
            self.selected = wanted;
            messages.push(self.select_message(wanted));
        }
        if self.video_disabled {
            messages.push(json!({"kind": "set-video-enabled", "enabled": false}));
        }
        messages.push(request_keyframe());
        messages
    }

    pub fn streams_changed(&mut self, streams: Vec<StreamInfo>) -> Vec<Value> {
        let previous = self.selected;
        self.streams = streams;
        if self.pinned {
            // Never another live: the relay moved this connection to one, so it stops.
            if self.selected.is_some() && !self.is_watching() {
                self.selected = None;
                self.ended = true;
                return vec![select(None, false)];
            }
            return Vec::new();
        }
        // The watched live ended: the relay already moved this connection elsewhere.
        if self.selected.is_some() && !self.is_watching() {
            self.selected = self.streams.first().map(|s| s.slot).or(self.selected);
        }
        let wanted = self.auto(self.selected);
        if wanted != self.selected {
            self.selected = wanted;
            return vec![self.select_message(wanted)];
        }
        if self.is_watching() && self.selected != previous && !self.paused_here {
            return vec![request_keyframe()];
        }
        Vec::new()
    }

    /// A live picked in the sidebar, in this room.
    pub fn pick(&mut self, slot: u8) -> Vec<Value> {
        self.has_left = false;
        self.own_picked = self
            .streams
            .iter()
            .any(|s| s.slot == slot && is_own(s, &self.user_id));
        if self.selected == Some(slot) {
            return Vec::new();
        }
        self.selected = Some(slot);
        vec![self.select_message(Some(slot))]
    }

    /// A live picked in another room: it is selected once that room's join lands.
    pub fn hop(&mut self, slot: u8, own: bool) {
        self.has_left = false;
        self.own_picked = own;
        self.pending = Some(slot);
        self.streams.clear();
        self.selected = None;
    }

    /// "Sair da live".
    pub fn leave(&mut self) -> Vec<Value> {
        if self.selected.is_none() {
            return Vec::new();
        }
        self.last_left = self.selected;
        self.has_left = true;
        self.selected = None;
        vec![select(None, false)]
    }

    pub fn idle_button_pressed(&mut self, button: IdleButton) -> Vec<Value> {
        match button {
            IdleButton::Resume => vec![json!({"kind": "resume-viewing"})],
            IdleButton::Rewatch { .. } => {
                let Some(slot) = self.rewatch_slot() else {
                    return Vec::new();
                };
                self.has_left = false;
                self.own_picked = false;
                self.selected = Some(slot);
                vec![self.select_message(Some(slot))]
            }
        }
    }

    pub fn toggle_video(&mut self) -> Vec<Value> {
        self.video_disabled = !self.video_disabled;
        vec![json!({"kind": "set-video-enabled", "enabled": !self.video_disabled})]
    }

    pub fn status_text(&self) -> String {
        let viewers = self.viewer_count;
        if self.streams.len() > 1 {
            format!(
                "{} transmissões — {viewers} espectador(es).",
                self.streams.len()
            )
        } else if self.has_presenter() && self.is_self() {
            format!("Sua transmissão — {viewers} espectador(es).")
        } else if self.has_presenter() {
            format!("{viewers} espectador(es).")
        } else {
            format!("{viewers} pessoa(s) na sala.")
        }
    }

    /// The idle screen, when it shows (watchView.ts's render).
    pub fn idle(&self) -> Option<Idle> {
        let idle = |title, subtitle, button| {
            Some(Idle {
                title,
                subtitle,
                button,
            })
        };
        if self.paused_here && self.has_presenter() {
            return idle(
                "Pausado para economizar banda",
                "Você está conectado em outra aba.",
                Some(IdleButton::Resume),
            );
        }
        let rewatch = self.rewatch_slot();
        if self.selected.is_none() && rewatch.is_some() {
            let label = if rewatch == self.last_left {
                "Voltar a assistir"
            } else {
                "Assistir"
            };
            return idle(
                "Você não está assistindo nenhuma live",
                "Escolha uma transmissão na barra lateral para assistir.",
                Some(IdleButton::Rewatch { label }),
            );
        }
        if self.selected.is_none() && self.has_presenter() {
            return idle(
                "Você está transmitindo",
                "Sua live não abre sozinha aqui, para não gastar sua internet. Se quiser ver, clique nela na barra lateral.",
                None,
            );
        }
        if self.is_self() && self.current().is_some_and(|s| s.paused) {
            return idle(
                "Sua live está pausada",
                "Ninguém está assistindo, então ela não gasta sua internet. Volta sozinha quando alguém abrir.",
                None,
            );
        }
        if self.is_watching() && self.video_disabled {
            return if self.is_self() {
                idle(
                    "Vídeo desativado",
                    "Sua prévia está oculta. Clique no ícone de câmera para mostrar de novo.",
                    None,
                )
            } else {
                idle(
                    "Somente áudio",
                    "O vídeo está desativado. Clique no ícone de câmera para reativar.",
                    None,
                )
            };
        }
        if !self.has_presenter() {
            return idle(
                "Ninguém está transmitindo",
                "Assim que alguém compartilhar a tela na call, aparece aqui.",
                None,
            );
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(slot: u8, presenter: &str) -> StreamInfo {
        StreamInfo {
            slot,
            presenter_id: Some(presenter.to_owned()),
            audio: None,
            paused: false,
            gain: None,
            layers: None,
            audio_apps: None,
            remote_control: false,
        }
    }

    fn kinds(messages: &[Value]) -> Vec<String> {
        messages
            .iter()
            .map(|m| format!("{}:{}", m["kind"].as_str().unwrap_or(""), m["slot"]))
            .collect()
    }

    #[test]
    fn joining_picks_someone_elses_live_never_your_own() {
        let mut watch = Watch::new("me");
        let messages = watch.joined(false, 2, vec![stream(0, "me"), stream(1, "ana")]);
        assert_eq!(watch.selected, Some(1));
        assert_eq!(
            kinds(&messages),
            ["select-stream:1", "request-keyframe:null"]
        );
    }

    #[test]
    fn with_only_your_own_live_you_are_told_so() {
        let mut watch = Watch::new("me");
        watch.joined(false, 1, vec![stream(0, "me")]);
        assert_eq!(watch.selected, None);
        assert_eq!(
            watch.idle().map(|i| i.title),
            Some("Você está transmitindo")
        );
    }

    #[test]
    fn leaving_stays_out_until_asked_back() {
        let mut watch = Watch::new("me");
        watch.joined(false, 2, vec![stream(1, "ana")]);
        assert_eq!(kinds(&watch.leave()), ["select-stream:null"]);
        assert!(
            watch
                .streams_changed(vec![stream(1, "ana"), stream(2, "bia")])
                .is_empty()
        );
        let button = watch.idle().and_then(|idle| idle.button).expect("a button");
        assert_eq!(button.label(), "Voltar a assistir");
        assert_eq!(
            kinds(&watch.idle_button_pressed(button)),
            ["select-stream:1"]
        );
    }

    #[test]
    fn opening_your_own_live_is_a_preview() {
        let mut watch = Watch::new("me");
        watch.joined(false, 1, vec![stream(0, "me"), stream(1, "ana")]);
        let messages = watch.pick(0);
        assert_eq!(messages[0]["preview"], true);
        // And it is kept when the list changes.
        assert!(
            watch
                .streams_changed(vec![stream(0, "me"), stream(1, "ana")])
                .is_empty()
        );
        assert_eq!(watch.selected, Some(0));
    }

    #[test]
    fn when_the_watched_live_ends_another_one_plays() {
        let mut watch = Watch::new("me");
        watch.joined(false, 1, vec![stream(1, "ana"), stream(2, "bia")]);
        let messages = watch.streams_changed(vec![stream(2, "bia")]);
        assert_eq!(watch.selected, Some(2));
        assert_eq!(kinds(&messages), ["request-keyframe:null"]);
    }

    #[test]
    fn a_hop_selects_the_picked_live_once_joined() {
        let mut watch = Watch::new("me");
        watch.hop(3, false);
        watch.joined(true, 0, vec![stream(1, "ana"), stream(3, "bia")]);
        assert_eq!(watch.selected, Some(3));
    }

    #[test]
    fn a_pinned_live_stays_on_its_live_and_ends_with_it() {
        let mut watch = Watch::pinned("me", 2, false);
        let messages = watch.joined(false, 2, vec![stream(1, "ana"), stream(2, "bia")]);
        assert_eq!(watch.selected, Some(2));
        assert_eq!(kinds(&messages)[0], "select-stream:2");
        assert!(watch.streams_changed(vec![stream(2, "bia")]).is_empty());
        assert_eq!(watch.selected, Some(2));
        let messages = watch.streams_changed(vec![stream(1, "ana")]);
        assert_eq!(kinds(&messages), ["select-stream:null"]);
        assert!(watch.ended());
    }

    #[test]
    fn a_pinned_live_already_gone_ends_on_join() {
        let mut watch = Watch::pinned("me", 4, false);
        watch.joined(false, 1, vec![stream(1, "ana")]);
        assert_eq!(watch.selected, None);
        assert!(watch.ended());
    }

    #[test]
    fn status_line_counts_viewers() {
        let mut watch = Watch::new("me");
        assert_eq!(watch.status_text(), "0 pessoa(s) na sala.");
        watch.joined(false, 4, vec![stream(1, "ana")]);
        assert_eq!(watch.status_text(), "4 espectador(es).");
    }
}
