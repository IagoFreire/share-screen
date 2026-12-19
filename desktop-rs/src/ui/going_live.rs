//! Your own live (main.ts's liveController): the Transmitir dialog, going live off the UI
//! thread, the audience in the panel, alerts, and asking when you leave the channel.

use super::remote_windows::{RemoteAction, RemoteUi};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui::{self, Rect};
use tokio::runtime::Handle;

use super::dialog;
use super::transmit::{TransmitAction, TransmitDialog};
use super::{Event, Events};
use crate::broadcast::live::{AudioChoice, Live, LiveRequest, LiveStatus};
use crate::broadcast::quality::AudioQuality;
use crate::broadcast::sounds::{self, JoinChime};
use crate::place::LivePlace;
use crate::relay::presenter::Joining;
use crate::relay::room::RoomTarget;

const GO_LIVE_FAILED: &str = "Não foi possível entrar ao vivo.";

/// Numbers each attempt, so news from an ended one is ignored.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub enum LiveEvent {
    Started(Result<Live, String>),
    Status(LiveStatus),
}

/// What the live has to tell you even with the window out of sight (`api.notify`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// "Sua transmissão parou", with why.
    Stopped(String),
    /// Someone knocked (the other alerts pass for the real thing and say nothing).
    Knock,
}

/// Who watches, as the panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audience {
    pub watchers: u32,
    pub video_watchers: u32,
}

/// What going live needs from the logged-in app.
pub struct Connection<'a> {
    pub runtime: &'a Handle,
    pub events: &'a Events,
    pub url: String,
    pub user_id: String,
    pub token: String,
}

#[derive(Default)]
pub struct Broadcasting {
    dialog: Option<TransmitDialog>,
    /// Where the open dialog sends the live.
    dialog_place: Option<LivePlace>,
    live: Option<Live>,
    live_room: Option<String>,
    attempt: u64,
    audience: Option<Audience>,
    chime: JoinChime,
    asked_about_leaving: bool,
    confirming_leave: bool,
    remote: RemoteUi,
}

impl Broadcasting {
    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// `None` until the relay first says who watches.
    pub fn audience(&self) -> Option<Audience> {
        self.audience.filter(|_| self.is_live())
    }

    /// The panel's button: ends a live, or opens the dialog for `place`.
    pub fn transmit_clicked(&mut self, place: Option<LivePlace>, settings: std::path::PathBuf) {
        if self.is_live() {
            self.end();
            return;
        }
        let Some(place) = place else {
            return;
        };
        if self.dialog.is_none() {
            self.dialog = Some(TransmitDialog::open(place.name.clone(), settings));
            self.dialog_place = Some(place);
        }
    }

    pub fn end(&mut self) {
        if let Some(live) = self.take_live() {
            // Stopping joins the capture and encoder threads: not on the UI thread.
            std::thread::spawn(move || live.stop());
        }
    }

    /// Ends the live before returning, for quitting: the relay hears it stop.
    pub fn end_now(&mut self) {
        if let Some(live) = self.take_live() {
            live.stop();
        }
    }

    fn take_live(&mut self) -> Option<Live> {
        self.audience = None;
        self.chime = JoinChime::default();
        self.asked_about_leaving = false;
        self.confirming_leave = false;
        self.live_room = None;
        self.remote.clear();
        self.live.take()
    }

    pub fn on_event(&mut self, attempt: u64, event: LiveEvent) -> Option<Notice> {
        if attempt != self.attempt {
            if let LiveEvent::Started(Ok(live)) = event {
                std::thread::spawn(move || live.stop());
            }
            return None;
        }
        match event {
            LiveEvent::Started(Ok(live)) => {
                self.live = Some(live);
                self.live_room = self.dialog_place.take().map(|place| place.room_id);
                self.dialog = None;
            }
            LiveEvent::Started(Err(message)) => {
                if let Some(dialog) = &mut self.dialog {
                    dialog.busy = false;
                    dialog.error = message;
                }
            }
            LiveEvent::Status(LiveStatus::Audience {
                watchers,
                video_watchers,
            }) => {
                self.chime.on_audience(watchers);
                self.audience = Some(Audience {
                    watchers,
                    video_watchers,
                });
            }
            LiveEvent::Status(LiveStatus::Alert(sound)) => {
                sounds::play_alert(&sound);
                return (sound == "knock").then_some(Notice::Knock);
            }
            LiveEvent::Status(LiveStatus::Ended(message)) => {
                self.end();
                return message.map(Notice::Stopped);
            }
            LiveEvent::Status(LiveStatus::RemoteState { state, user_id, area }) => {
                self.remote.on_state(&state, &user_id, area);
            }
        }
        None
    }

    /// "Dar controle" on someone in the viewer list.
    pub fn grant_remote(&mut self, user_id: &str, name: &str) {
        if let Some(live) = &self.live {
            self.remote.on_grant(user_id.to_owned(), name.to_owned());
            live.grant_remote(user_id);
        }
    }

    /// "Tirar controle" in the viewer list, same as "Tomar de volta".
    pub fn take_remote_back(&self) {
        if let Some(live) = &self.live {
            live.release_remote();
        }
    }

    pub fn needs_remote_windows(&self) -> bool {
        self.remote.needs_windows()
    }

    fn show_remote(&mut self, ctx: &egui::Context) {
        let actions = self.remote.show(ctx);
        let Some(live) = &self.live else {
            return;
        };
        for action in actions {
            match action {
                RemoteAction::TakeBack => live.release_remote(),
                RemoteAction::Blocked(rect) => live.set_remote_blocked(rect),
            }
        }
    }

    /// Where you are now; leaving the live's room asks once whether to end it.
    pub fn where_you_are(&mut self, here: &[String], known: bool) {
        let Some(room) = &self.live_room else {
            return;
        };
        if here.contains(room) || !known {
            self.asked_about_leaving = false;
            return;
        }
        if !self.asked_about_leaving {
            self.asked_about_leaving = true;
            self.confirming_leave = true;
        }
    }

    /// The dialog and the leave question, over `area` (the window under the title bar).
    pub fn show(&mut self, ctx: &egui::Context, area: Rect, connection: Connection<'_>) {
        self.show_remote(ctx);
        if self.confirming_leave {
            let answer = dialog::confirm(
                ctx,
                area,
                "Você saiu de onde está transmitindo",
                "Sua transmissão continua no ar para quem está lá. Quer encerrar agora?",
                "Encerrar transmissão",
                "Continuar transmitindo",
            );
            match answer {
                Some(true) => self.end(),
                Some(false) => self.confirming_leave = false,
                None => {}
            }
        }
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match dialog.show(ctx, area) {
            Some(TransmitAction::Close) => {
                self.dialog = None;
                self.dialog_place = None;
            }
            Some(TransmitAction::GoLive {
                target,
                quality,
                audio,
            }) => {
                let Some(place) = self.dialog_place.clone() else {
                    return;
                };
                let (audio_quality, source) = match audio {
                    Some((quality, source)) => (quality, Some(source)),
                    None => (AudioQuality::High, None),
                };
                let request = LiveRequest {
                    target,
                    quality,
                    audio: AudioChoice {
                        source,
                        quality: audio_quality,
                    },
                    joining: Joining {
                        url: connection.url,
                        user_id: connection.user_id,
                        token: connection.token,
                        target: RoomTarget {
                            room_id: place.room_id,
                            guild_id: place.guild_id,
                        },
                    },
                };
                self.attempt = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                start(
                    connection.runtime.clone(),
                    connection.events.clone(),
                    self.attempt,
                    request,
                );
            }
            None => {}
        }
    }
}

impl Drop for Broadcasting {
    fn drop(&mut self) {
        self.end();
    }
}

fn start(runtime: Handle, events: Events, attempt: u64, request: LiveRequest) {
    std::thread::spawn(move || {
        let status_events = events.clone();
        let notify = Arc::new(move |status| {
            status_events.send(Event::Live {
                attempt,
                event: LiveEvent::Status(status),
            });
        });
        let started = Live::start(&runtime, request, notify).map_err(|error| {
            eprintln!("Going live failed: {error:#}");
            user_message(&error)
        });
        events.send(Event::Live {
            attempt,
            event: LiveEvent::Started(started),
        });
    });
}

/// Our own messages are already in Portuguese; library errors get the generic one.
fn user_message(error: &anyhow::Error) -> String {
    let is_ours = error.chain().count() == 1
        && error.downcast_ref::<std::io::Error>().is_none()
        && error
            .downcast_ref::<tokio_tungstenite::tungstenite::Error>()
            .is_none()
        && error.downcast_ref::<windows::core::Error>().is_none();
    if is_ours {
        error.to_string()
    } else {
        GO_LIVE_FAILED.to_owned()
    }
}
