//! One relay room over /ws, as watchView.ts joins it: join, then ask for the active
//! broadcasts every few seconds. It watches nothing yet (the player is phase 3), so the
//! relay sends it no video or sound.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

use super::ActiveBroadcast;
use super::frame::{decode_control, encode_control};

/// How often the broadcast list is refreshed (`BROADCASTS_POLL_INTERVAL_MS`).
const BROADCASTS_POLL: Duration = Duration::from_secs(5);
const RECONNECT_DELAY: Duration = Duration::from_secs(3);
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
    },
    Broadcasts(Vec<ActiveBroadcast>),
    /// The relay will not let this user in (not an admin, not in that channel…).
    Refused(String),
    SessionInvalid,
    Disconnected,
}

/// Closing the connection is dropping it.
pub struct RoomConnection {
    task: JoinHandle<()>,
}

impl Drop for RoomConnection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub type Notify = Arc<dyn Fn(RoomEvent) + Send + Sync>;

struct Session {
    url: String,
    target: RoomTarget,
    user_id: String,
    token: String,
    notify: Notify,
}

enum End {
    /// The relay said no: trying again would only get the same answer.
    Stop,
    Dropped,
}

pub fn connect(
    runtime: &Handle,
    url: String,
    target: RoomTarget,
    user_id: String,
    token: String,
    notify: Notify,
) -> RoomConnection {
    let session = Session {
        url,
        target,
        user_id,
        token,
        notify,
    };
    RoomConnection {
        task: runtime.spawn(session.run()),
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

/// What a control message from the relay means here; `None` for the ones phase 2 ignores.
pub fn interpret(message: &Value) -> Option<RoomEvent> {
    match message["kind"].as_str()? {
        "joined" => Some(RoomEvent::Joined {
            is_admin: message["isAdmin"].as_bool().unwrap_or(false),
        }),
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
    async fn run(self) {
        loop {
            let end = match tokio_tungstenite::connect_async(self.url.as_str()).await {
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
        json!({
            "kind": "join",
            "roomId": self.target.room_id,
            "userId": self.user_id,
            "guildId": self.target.guild_id,
            "session": self.token,
            "watchNothing": true,
        })
    }

    async fn serve<S>(&self, socket: tokio_tungstenite::WebSocketStream<S>) -> End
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
        loop {
            tokio::select! {
                _ = poll.tick(), if joined => {
                    if sink.send(control(&request)).await.is_err() {
                        return End::Dropped;
                    }
                }
                incoming = stream.next() => {
                    let bytes = match incoming {
                        Some(Ok(Message::Binary(bytes))) => bytes,
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return End::Dropped,
                        Some(Ok(_)) => continue,
                    };
                    let Some(event) = decode_control(&bytes).as_ref().and_then(interpret) else {
                        continue;
                    };
                    let stop = matches!(event, RoomEvent::Refused(_) | RoomEvent::SessionInvalid);
                    if matches!(event, RoomEvent::Joined { .. }) {
                        joined = true;
                        if sink.send(control(&request)).await.is_err() {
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
        assert_eq!(
            interpret(&json!({"kind": "joined", "isAdmin": true, "streams": []})),
            Some(RoomEvent::Joined { is_admin: true })
        );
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
            None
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
}
