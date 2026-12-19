//! One relay room over /ws, as watchView.ts joins it: join (watching nothing until the
//! player picks), ask for the active broadcasts every few seconds, hand media frames to
//! the player as they arrive, and send the player's control messages.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

use super::frame::{Frame, FrameType, decode, decode_control, encode_control};
use super::{ActiveBroadcast, AppAudioStatus, RoomViewer, StreamInfo};

/// How often the broadcast list is refreshed (`BROADCASTS_POLL_INTERVAL_MS`).
const BROADCASTS_POLL: Duration = Duration::from_secs(5);
const RECONNECT_DELAY: Duration = Duration::from_millis(1500);
/// Control messages ride on the presenter slot.
const CONTROL_SLOT: u8 = 0;

#[derive(Debug, Clone, PartialEq)]
pub struct RoomTarget {
    pub room_id: String,
    pub guild_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RoomEvent {
    Joined {
        is_admin: bool,
        viewer_count: u32,
        streams: Vec<StreamInfo>,
    },
    StreamsChanged(Vec<StreamInfo>),
    ViewerCount(u32),
    /// Another window of this user receives the live now.
    ViewingPaused,
    ViewingResumed,
    Broadcasts(Vec<ActiveBroadcast>),
    /// Who is in the room, answering `request-viewers`.
    Viewers(Vec<RoomViewer>),
    /// What a desktop live's per-app audio captures (admins only).
    AudioStatus {
        slot: u8,
        status: Option<AppAudioStatus>,
    },
    /// Where this viewer's remote-control request for `slot` stands.
    RemoteControl {
        slot: u8,
        state: crate::remote::ControlState,
    },
    /// The simulcast version the relay now sends.
    LayerChanged(u8),
    RoomFull,
    /// The relay will not let this user in (not an admin, not in that channel…).
    Refused(String),
    SessionInvalid,
    Disconnected,
}

/// Where media frames go, straight from the network thread.
pub type MediaSink = Arc<dyn Fn(&Frame<'_>) + Send + Sync>;
pub type Notify = Arc<dyn Fn(RoomEvent) + Send + Sync>;

enum Command {
    Send(Value),
    /// Join another room on the same socket (an admin opening a live elsewhere).
    Hop(RoomTarget),
}

/// Sends control messages to the relay; cheap to clone, usable from any thread.
#[derive(Clone)]
pub struct ControlSender(UnboundedSender<Command>);

impl ControlSender {
    pub fn send(&self, message: Value) {
        let _ = self.0.send(Command::Send(message));
    }

    pub fn hop(&self, target: RoomTarget) {
        let _ = self.0.send(Command::Hop(target));
    }
}

/// Closing the connection is dropping it.
pub struct RoomConnection {
    task: JoinHandle<()>,
    commands: UnboundedSender<Command>,
}

impl RoomConnection {
    pub fn control(&self) -> ControlSender {
        ControlSender(self.commands.clone())
    }
}

impl Drop for RoomConnection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct Endpoints {
    pub url: String,
    pub user_id: String,
    pub token: String,
    /// An admin's "assistir oculto", sent with every join so they are never counted.
    pub hidden: Arc<AtomicBool>,
    /// Asks for the active broadcasts every few seconds; an extra live in the grid
    /// doesn't need the list, the main player's connection keeps it.
    pub polls_broadcasts: bool,
}

struct Session {
    endpoints: Endpoints,
    target: RoomTarget,
    notify: Notify,
    media: MediaSink,
    commands: UnboundedReceiver<Command>,
}

enum End {
    /// The relay said no, or the connection was closed here: don't try again.
    Stop,
    Dropped,
}

pub fn connect(
    runtime: &Handle,
    endpoints: Endpoints,
    target: RoomTarget,
    notify: Notify,
    media: MediaSink,
) -> RoomConnection {
    let (commands, receiver) = unbounded_channel();
    let session = Session {
        endpoints,
        target,
        notify,
        media,
        commands: receiver,
    };
    RoomConnection {
        task: runtime.spawn(session.run()),
        commands,
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

fn control(message: &Value) -> Message {
    Message::Binary(encode_control(CONTROL_SLOT, message, now_ms()).into())
}

fn streams(value: &Value) -> Option<Vec<StreamInfo>> {
    serde_json::from_value(value.clone()).ok()
}

/// What a control message from the relay means here; `None` for the ones not used yet.
pub fn interpret(message: &Value) -> Option<RoomEvent> {
    match message["kind"].as_str()? {
        "joined" => Some(RoomEvent::Joined {
            is_admin: message["isAdmin"].as_bool().unwrap_or(false),
            viewer_count: message["viewerCount"].as_u64().unwrap_or(0) as u32,
            streams: streams(&message["streams"]).unwrap_or_default(),
        }),
        "streams-changed" => Some(RoomEvent::StreamsChanged(streams(&message["streams"])?)),
        "viewer-count" => Some(RoomEvent::ViewerCount(message["count"].as_u64()? as u32)),
        "viewing-paused" => Some(RoomEvent::ViewingPaused),
        "viewing-resumed" => Some(RoomEvent::ViewingResumed),
        "room-full" => Some(RoomEvent::RoomFull),
        "viewers" => Some(RoomEvent::Viewers(
            serde_json::from_value(message["viewers"].clone()).ok()?,
        )),
        "audio-status" => Some(RoomEvent::AudioStatus {
            slot: u8::try_from(message["slot"].as_u64()?).ok()?,
            status: serde_json::from_value(message["status"].clone()).ok()?,
        }),
        "remote-control-state" => Some(RoomEvent::RemoteControl {
            slot: u8::try_from(message["slot"].as_u64()?).ok()?,
            state: crate::remote::ControlState::from_json(message)?,
        }),
        "layer-changed" => Some(RoomEvent::LayerChanged(
            u8::try_from(message["layer"].as_u64()?).ok()?,
        )),
        "active-broadcasts" => {
            let broadcasts = serde_json::from_value(message["broadcasts"].clone()).ok()?;
            Some(RoomEvent::Broadcasts(broadcasts))
        }
        "error" if message["code"] == "invalid-session" => Some(RoomEvent::SessionInvalid),
        "error" => Some(RoomEvent::Refused(
            message["message"].as_str().unwrap_or_default().to_owned(),
        )),
        _ => None,
    }
}

impl Session {
    async fn run(mut self) {
        loop {
            let end = match tokio_tungstenite::connect_async(self.endpoints.url.as_str()).await {
                Ok((socket, _)) => self.serve(socket).await,
                Err(_) => End::Dropped,
            };
            match end {
                End::Stop => return,
                End::Dropped => (self.notify)(RoomEvent::Disconnected),
            }
            tokio::time::sleep(RECONNECT_DELAY).await;
        }
    }

    fn join_message(&self) -> Value {
        // Never the relay's default pick: it could be the user's own live, which would
        // cost them its download too. The player picks once joined (skipOwnBroadcast).
        json!({
            "kind": "join",
            "roomId": self.target.room_id,
            "userId": self.endpoints.user_id,
            "guildId": self.target.guild_id,
            "session": self.endpoints.token,
            "watchNothing": true,
            "hidden": self.endpoints.hidden.load(Ordering::Relaxed),
        })
    }

    async fn serve<S>(&mut self, socket: tokio_tungstenite::WebSocketStream<S>) -> End
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let (mut sink, mut stream) = socket.split();
        if sink.send(control(&self.join_message())).await.is_err() {
            return End::Dropped;
        }
        let request = json!({"kind": "request-active-broadcasts"});
        let mut poll = tokio::time::interval(BROADCASTS_POLL);
        let mut joined = false;
        let polls = self.endpoints.polls_broadcasts;
        loop {
            tokio::select! {
                _ = poll.tick(), if joined && polls => {
                    if sink.send(control(&request)).await.is_err() {
                        return End::Dropped;
                    }
                }
                command = self.commands.recv() => {
                    let message = match command {
                        Some(Command::Send(message)) => message,
                        Some(Command::Hop(target)) => {
                            self.target = target;
                            joined = false;
                            self.join_message()
                        }
                        None => return End::Stop,
                    };
                    if sink.send(control(&message)).await.is_err() {
                        return End::Dropped;
                    }
                }
                incoming = stream.next() => {
                    let bytes = match incoming {
                        Some(Ok(Message::Binary(bytes))) => bytes,
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return End::Dropped,
                        Some(Ok(_)) => continue,
                    };
                    let Some(frame) = decode(&bytes) else {
                        continue;
                    };
                    if frame.kind != FrameType::Control {
                        (self.media)(&frame);
                        continue;
                    }
                    let Some(event) = decode_control(&bytes).as_ref().and_then(interpret) else {
                        continue;
                    };
                    let stop = matches!(event, RoomEvent::Refused(_) | RoomEvent::SessionInvalid);
                    if matches!(event, RoomEvent::Joined { .. }) {
                        joined = true;
                        if polls && sink.send(control(&request)).await.is_err() {
                            return End::Dropped;
                        }
                    }
                    (self.notify)(event);
                    if stop {
                        return End::Stop;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_the_relays_answers() {
        let joined = interpret(&json!({"kind": "joined", "isAdmin": true, "viewerCount": 3,
            "streams": [{"slot": 1, "presenterId": "9", "audio": {"sampleRate": 48000, "channels": 2}}]}));
        let Some(RoomEvent::Joined {
            is_admin: true,
            viewer_count: 3,
            streams,
        }) = joined
        else {
            panic!("not joined: {joined:?}");
        };
        assert_eq!(streams[0].slot, 1);
        assert_eq!(streams[0].audio.map(|audio| audio.channels), Some(2));
        assert!(!streams[0].paused);
        assert_eq!(
            interpret(&json!({"kind": "error", "message": "x", "code": "invalid-session"})),
            Some(RoomEvent::SessionInvalid)
        );
        assert_eq!(
            interpret(&json!({"kind": "error", "message": "Só admins podem entrar aqui."})),
            Some(RoomEvent::Refused(
                "Só admins podem entrar aqui.".to_owned()
            ))
        );
        assert_eq!(
            interpret(&json!({"kind": "viewer-count", "count": 2})),
            Some(RoomEvent::ViewerCount(2))
        );
        assert_eq!(
            interpret(&json!({"kind": "layer-changed", "layer": 1, "auto": true})),
            Some(RoomEvent::LayerChanged(1))
        );
        assert_eq!(
            interpret(
                &json!({"kind": "viewers", "viewers": [
                    {"userId": "9", "name": null, "slot": 0},
                    {"userId": "8", "name": "Ana", "slot": 0, "canControl": true, "inControl": true},
                ]})
            ),
            Some(RoomEvent::Viewers(vec![
                RoomViewer {
                    user_id: Some("9".to_owned()),
                    name: None,
                    slot: Some(0),
                    can_control: false,
                    in_control: false,
                },
                RoomViewer {
                    user_id: Some("8".to_owned()),
                    name: Some("Ana".to_owned()),
                    slot: Some(0),
                    can_control: true,
                    in_control: true,
                },
            ]))
        );
        assert_eq!(
            interpret(&json!({"kind": "audio-status", "slot": 2, "status": null})),
            Some(RoomEvent::AudioStatus {
                slot: 2,
                status: None
            })
        );
    }

    #[test]
    fn reads_the_broadcast_list() {
        let message = json!({"kind": "active-broadcasts", "broadcasts": [{
            "roomId": "1", "guildId": null, "guildName": null, "channelName": null,
            "slot": 0, "presenterId": null, "presenterName": null, "viewerCount": 0
        }]});
        let Some(RoomEvent::Broadcasts(list)) = interpret(&message) else {
            panic!("not a broadcast list");
        };
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].room_id, "1");
    }

    #[test]
    fn reads_remote_control_for_the_viewer() {
        use crate::remote::ControlState;
        let joined = interpret(&json!({"kind": "joined", "isAdmin": false, "viewerCount": 1,
            "streams": [{"slot": 1, "presenterId": "9", "audio": null, "remoteControl": true},
                        {"slot": 2, "presenterId": "8", "audio": null}]}));
        let Some(RoomEvent::Joined { streams, .. }) = joined else { panic!("{joined:?}") };
        assert!(streams[0].remote_control);
        assert!(!streams[1].remote_control);
        assert_eq!(
            interpret(&json!({"kind": "remote-control-state", "slot": 1, "state": "ended",
                "userId": "5", "reason": "busy"})),
            Some(RoomEvent::RemoteControl { slot: 1, state: ControlState::Ended("busy".into()) })
        );
    }
}
