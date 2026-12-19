//! The presenter's own connection to the relay (desktop/broadcast.ts): joined
//! presenter-only, so watching on the main connection keeps playing; media out, the
//! relay's control messages in. No reconnecting: a dropped connection ends the live,
//! since the relay frees the slot and nobody would receive anything.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

use super::frame::{decode_control, encode_control};
use super::room::RoomTarget;

/// How long the relay gets to accept the presenter connection.
const JOIN_TIMEOUT: Duration = Duration::from_secs(10);
const CONTROL_SLOT: u8 = 0;

/// What the relay says to a presenter.
#[derive(Debug, Clone, PartialEq)]
pub enum PresenterEvent {
    Started {
        slot: u8,
    },
    KeyframeRequested {
        layer: Option<usize>,
    },
    StopRequested,
    Audience {
        watchers: u32,
        video_watchers: u32,
        shown_watchers: u32,
        shown_video_watchers: u32,
    },
    LayersInUse(Vec<usize>),
    Alert(String),
    AppAudioDisabled {
        exe: String,
        disabled: bool,
    },
    /// The mixes viewers need now besides the full one: (variant id, muted exes, lower case).
    AudioVariants(Vec<(u8, Vec<String>)>),
    /// A viewer asks to control this PC.
    RemoteControlRequested {
        user_id: String,
        name: Option<String>,
    },
    /// Where that request (or the control) stands now.
    RemoteControlState {
        state: crate::remote::ControlState,
        user_id: String,
    },
    /// Input from the viewer in control, already checked by the relay.
    RemoteInput(crate::remote::RemoteInputEvent),
    /// An `uplink-probe` came back.
    ProbeAnswered(u64),
    /// The relay ended it ("A transmissão foi encerrada: …").
    Error(String),
    Dropped,
}

/// `audio-variants`' list, ids kept to 1..=31 (what the frame's flags carry).
fn audio_variants(message: &Value) -> Option<Vec<(u8, Vec<String>)>> {
    Some(
        message["variants"]
            .as_array()?
            .iter()
            .filter_map(|variant| {
                let id = u8::try_from(variant["id"].as_u64()?).ok()?;
                let muted = variant["muted"]
                    .as_array()?
                    .iter()
                    .filter_map(|exe| exe.as_str().map(str::to_lowercase))
                    .collect();
                (1..=31).contains(&id).then_some((id, muted))
            })
            .collect(),
    )
}

fn count(message: &Value, key: &str) -> u32 {
    message[key].as_u64().unwrap_or(0) as u32
}

pub fn interpret(message: &Value) -> Option<PresenterEvent> {
    Some(match message["kind"].as_str()? {
        "presenting-started" => PresenterEvent::Started {
            slot: u8::try_from(message["slot"].as_u64()?).ok()?,
        },
        "request-keyframe" => PresenterEvent::KeyframeRequested {
            layer: message["layer"].as_u64().map(|layer| layer as usize),
        },
        "request-stop-presenting" => PresenterEvent::StopRequested,
        "audience-changed" => PresenterEvent::Audience {
            watchers: count(message, "watchers"),
            video_watchers: count(message, "videoWatchers"),
            shown_watchers: count(message, "shownWatchers"),
            shown_video_watchers: count(message, "shownVideoWatchers"),
        },
        "layers-in-use" => PresenterEvent::LayersInUse(
            message["layers"]
                .as_array()?
                .iter()
                .filter_map(|layer| layer.as_u64().map(|layer| layer as usize))
                .collect(),
        ),
        "play-alert" => PresenterEvent::Alert(message["sound"].as_str().unwrap_or("knock").into()),
        "set-app-audio-disabled" => PresenterEvent::AppAudioDisabled {
            exe: message["exe"].as_str()?.into(),
            disabled: message["disabled"].as_bool()?,
        },
        "audio-variants" => PresenterEvent::AudioVariants(audio_variants(message)?),
        "remote-control-requested" => PresenterEvent::RemoteControlRequested {
            user_id: message["userId"].as_str()?.into(),
            name: message["name"].as_str().map(Into::into),
        },
        "remote-control-state" => PresenterEvent::RemoteControlState {
            state: crate::remote::ControlState::from_json(message)?,
            user_id: message["userId"].as_str()?.into(),
        },
        "remote-input" => PresenterEvent::RemoteInput(crate::remote::RemoteInputEvent::from_json(
            &message["event"],
        )?),
        "uplink-probe-ack" => PresenterEvent::ProbeAnswered(message["id"].as_u64()?),
        "error" => PresenterEvent::Error(message["message"].as_str().unwrap_or_default().into()),
        _ => return None,
    })
}

enum Outgoing {
    Control(Value),
    Media(Vec<u8>),
}

/// Sends to the relay from any thread; dropping it closes the connection.
pub struct PresenterLink {
    outgoing: UnboundedSender<Outgoing>,
    queued: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl PresenterLink {
    pub fn control(&self, message: Value) {
        let _ = self.outgoing.send(Outgoing::Control(message));
    }

    pub fn media(&self, frame: Vec<u8>) {
        self.queued.fetch_add(frame.len(), Ordering::Relaxed);
        let _ = self.outgoing.send(Outgoing::Media(frame));
    }

    /// Media bytes handed over and not yet written to the socket: the upload gate's input.
    pub fn queued_bytes(&self) -> usize {
        self.queued.load(Ordering::Relaxed)
    }
}

impl Drop for PresenterLink {
    fn drop(&mut self) {
        let _ = self
            .outgoing
            .send(Outgoing::Control(json!({"kind": "stop-presenting"})));
        // The task ends once the stop is written and this sender is gone; a stuck socket
        // is cut after a moment.
        let task = self.task.abort_handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            task.abort();
        });
    }
}

pub struct Joining {
    pub url: String,
    pub user_id: String,
    pub token: String,
    pub target: RoomTarget,
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

fn control_message(message: &Value) -> Message {
    Message::Binary(encode_control(CONTROL_SLOT, message, now_ms()).into())
}

/// Connects and joins; events then arrive on `events` until the connection ends.
pub async fn open(
    joining: Joining,
    events: std::sync::mpsc::Sender<PresenterEvent>,
) -> Result<PresenterLink> {
    let connect = tokio_tungstenite::connect_async(joining.url.as_str());
    let (socket, _) = tokio::time::timeout(JOIN_TIMEOUT, connect)
        .await
        .map_err(|_| anyhow!("O servidor não respondeu. Tente de novo."))?
        .map_err(|_| anyhow!("Não foi possível conectar ao servidor."))?;
    let (mut sink, mut stream) = socket.split();
    let join = json!({
        "kind": "join",
        "roomId": joining.target.room_id,
        "userId": joining.user_id,
        "guildId": joining.target.guild_id,
        "session": joining.token,
        "presenterOnly": true,
    });
    sink.send(control_message(&join)).await?;
    tokio::time::timeout(JOIN_TIMEOUT, wait_joined(&mut stream))
        .await
        .map_err(|_| anyhow!("O servidor não respondeu. Tente de novo."))??;

    let (outgoing, mut receiver): (UnboundedSender<Outgoing>, UnboundedReceiver<Outgoing>) =
        unbounded_channel();
    let queued = Arc::new(AtomicUsize::new(0));
    let sent = queued.clone();
    let task = Handle::current().spawn(async move {
        loop {
            tokio::select! {
                next = receiver.recv() => {
                    let Some(next) = next else {
                        let _ = sink.close().await;
                        return;
                    };
                    let (message, media) = match next {
                        Outgoing::Control(message) => (control_message(&message), 0),
                        Outgoing::Media(frame) => {
                            let size = frame.len();
                            (Message::Binary(frame.into()), size)
                        }
                    };
                    let written = sink.send(message).await;
                    sent.fetch_sub(media, Ordering::Relaxed);
                    if written.is_err() {
                        let _ = events.send(PresenterEvent::Dropped);
                        return;
                    }
                }
                incoming = stream.next() => {
                    let bytes = match incoming {
                        Some(Ok(Message::Binary(bytes))) => bytes,
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                            let _ = events.send(PresenterEvent::Dropped);
                            return;
                        }
                        Some(Ok(_)) => continue,
                    };
                    if let Some(event) = decode_control(&bytes).as_ref().and_then(interpret) {
                        let _ = events.send(event);
                    }
                }
            }
        }
    });
    Ok(PresenterLink {
        outgoing,
        queued,
        task,
    })
}

async fn wait_joined<S>(stream: &mut S) -> Result<()>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    while let Some(incoming) = stream.next().await {
        let Ok(Message::Binary(bytes)) = incoming else {
            if incoming.is_err() {
                break;
            }
            continue;
        };
        let Some(message) = decode_control(&bytes) else {
            continue;
        };
        match message["kind"].as_str() {
            Some("joined") => return Ok(()),
            Some("room-full") => bail!("A sala está cheia."),
            Some("error") => bail!("{}", message["message"].as_str().unwrap_or_default()),
            _ => {}
        }
    }
    bail!("A conexão com o servidor caiu.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_what_the_relay_tells_a_presenter() {
        assert_eq!(
            interpret(&json!({"kind": "uplink-probe-ack", "id": 7})),
            Some(PresenterEvent::ProbeAnswered(7))
        );
        assert_eq!(
            interpret(&json!({"kind": "presenting-started", "slot": 3})),
            Some(PresenterEvent::Started { slot: 3 })
        );
        assert_eq!(
            interpret(&json!({"kind": "request-keyframe"})),
            Some(PresenterEvent::KeyframeRequested { layer: None })
        );
        assert_eq!(
            interpret(&json!({"kind": "request-keyframe", "layer": 1})),
            Some(PresenterEvent::KeyframeRequested { layer: Some(1) })
        );
        assert_eq!(
            interpret(
                &json!({"kind": "audience-changed", "watchers": 2, "videoWatchers": 1,
                "shownWatchers": 1, "shownVideoWatchers": 1})
            ),
            Some(PresenterEvent::Audience {
                watchers: 2,
                video_watchers: 1,
                shown_watchers: 1,
                shown_video_watchers: 1
            })
        );
        assert_eq!(
            interpret(&json!({"kind": "layers-in-use", "layers": [0, 2]})),
            Some(PresenterEvent::LayersInUse(vec![0, 2]))
        );
        assert_eq!(
            interpret(
                &json!({"kind": "set-app-audio-disabled", "exe": "spotify.exe", "disabled": true})
            ),
            Some(PresenterEvent::AppAudioDisabled {
                exe: "spotify.exe".into(),
                disabled: true
            })
        );
        assert_eq!(
            interpret(&json!({"kind": "audio-variants", "variants": [
                {"id": 1, "muted": ["Spotify.exe"]}, {"id": 40, "muted": []}
            ]})),
            Some(PresenterEvent::AudioVariants(vec![(
                1,
                vec!["spotify.exe".into()]
            )]))
        );
        assert_eq!(
            interpret(&json!({"kind": "error", "message": "x"})),
            Some(PresenterEvent::Error("x".into()))
        );
        assert_eq!(
            interpret(&json!({"kind": "viewer-count", "count": 1})),
            None
        );
    }

    #[test]
    fn understands_remote_control_messages() {
        use crate::remote::{ControlState, RemoteInputEvent};
        assert_eq!(
            interpret(&json!({"kind": "remote-control-requested", "userId": "7", "name": "Ana"})),
            Some(PresenterEvent::RemoteControlRequested { user_id: "7".into(), name: Some("Ana".into()) })
        );
        assert_eq!(
            interpret(&json!({"kind": "remote-control-state", "slot": 0, "state": "active", "userId": "7"})),
            Some(PresenterEvent::RemoteControlState { state: ControlState::Active, user_id: "7".into() })
        );
        assert_eq!(
            interpret(&json!({"kind": "remote-input", "event": {"t": "move", "x": 0.5, "y": 0.5}})),
            Some(PresenterEvent::RemoteInput(RemoteInputEvent::Move { x: 0.5, y: 0.5 }))
        );
        assert_eq!(interpret(&json!({"kind": "remote-input", "event": {"t": "move", "x": 5, "y": 0}})), None);
    }
}
