//! The wire form of remote-control messages, mirroring shared/src/protocol.ts.

use serde_json::{Value, json};

/// The same limits as `isRemoteInputEvent` in the shared protocol.
pub const MAX_TEXT: usize = 32;
pub const MAX_KEY_NAME: usize = 24;
pub const MAX_WHEEL: f32 = 20.0;
/// Events a second the presenter injects at most, like the relay's cap.
pub const INPUT_PER_SECOND: u32 = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl MouseButton {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "middle" => Self::Middle,
            _ => return None,
        })
    }
}

/// One input event; x and y are 0..=1 over the transmitted picture.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteInputEvent {
    Move { x: f32, y: f32 },
    Button { button: MouseButton, down: bool, x: f32, y: f32 },
    Wheel { dx: f32, dy: f32 },
    Key { key: String, down: bool },
    Text(String),
    Modifiers { ctrl: bool, shift: bool, alt: bool },
}

fn unit(value: &Value) -> Option<f32> {
    let number = value.as_f64()? as f32;
    (number.is_finite() && (0.0..=1.0).contains(&number)).then_some(number)
}

fn wheel(value: &Value) -> Option<f32> {
    let number = value.as_f64()? as f32;
    (number.is_finite() && number.abs() <= MAX_WHEEL).then_some(number)
}

fn short(value: &Value, max: usize) -> Option<String> {
    let text = value.as_str()?;
    let length = text.encode_utf16().count();
    (length > 0 && length <= max).then(|| text.to_owned())
}

impl RemoteInputEvent {
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(match value["t"].as_str()? {
            "move" => Self::Move { x: unit(&value["x"])?, y: unit(&value["y"])? },
            "button" => Self::Button {
                button: MouseButton::from_name(value["button"].as_str()?)?,
                down: value["down"].as_bool()?,
                x: unit(&value["x"])?,
                y: unit(&value["y"])?,
            },
            "wheel" => Self::Wheel { dx: wheel(&value["dx"])?, dy: wheel(&value["dy"])? },
            "key" => Self::Key {
                key: short(&value["key"], MAX_KEY_NAME)?,
                down: value["down"].as_bool()?,
            },
            "text" => Self::Text(short(&value["text"], MAX_TEXT)?),
            "modifiers" => Self::Modifiers {
                ctrl: value["ctrl"].as_bool()?,
                shift: value["shift"].as_bool()?,
                alt: value["alt"].as_bool()?,
            },
            _ => return None,
        })
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Move { x, y } => json!({"t": "move", "x": x, "y": y}),
            Self::Button { button, down, x, y } => {
                json!({"t": "button", "button": button.name(), "down": down, "x": x, "y": y})
            }
            Self::Wheel { dx, dy } => json!({"t": "wheel", "dx": dx, "dy": dy}),
            Self::Key { key, down } => json!({"t": "key", "key": key, "down": down}),
            Self::Text(text) => json!({"t": "text", "text": text}),
            Self::Modifiers { ctrl, shift, alt } => {
                json!({"t": "modifiers", "ctrl": ctrl, "shift": shift, "alt": alt})
            }
        }
    }
}

/// `remote-control-state`'s `state`, with the reason when it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlState {
    Pending,
    Active,
    Ended(String),
}

impl ControlState {
    pub fn from_json(message: &Value) -> Option<Self> {
        Some(match message["state"].as_str()? {
            "pending" => Self::Pending,
            "active" => Self::Active,
            "ended" => Self::Ended(message["reason"].as_str().unwrap_or("released").into()),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_event_survives_a_round_trip() {
        let events = [
            RemoteInputEvent::Move { x: 0.25, y: 1.0 },
            RemoteInputEvent::Button { button: MouseButton::Right, down: true, x: 0.5, y: 0.0 },
            RemoteInputEvent::Wheel { dx: 0.0, dy: -3.0 },
            RemoteInputEvent::Key { key: "Enter".into(), down: false },
            RemoteInputEvent::Text("ção".into()),
            RemoteInputEvent::Modifiers { ctrl: true, shift: false, alt: true },
        ];
        for event in events {
            assert_eq!(RemoteInputEvent::from_json(&event.to_json()), Some(event.clone()), "{event:?}");
        }
    }

    #[test]
    fn refuses_what_the_relay_would_refuse() {
        for value in [
            json!({"t": "move", "x": 1.5, "y": 0}),
            json!({"t": "move", "x": -0.1, "y": 0}),
            json!({"t": "text", "text": "a".repeat(33)}),
            json!({"t": "text", "text": ""}),
            json!({"t": "key", "key": "K".repeat(25), "down": true}),
            json!({"t": "wheel", "dx": 21, "dy": 0}),
            json!({"t": "button", "button": "x1", "down": true, "x": 0, "y": 0}),
            json!({"t": "teleport", "x": 0, "y": 0}),
            json!("move"),
        ] {
            assert_eq!(RemoteInputEvent::from_json(&value), None, "{value}");
        }
    }

    #[test]
    fn reads_control_states() {
        assert_eq!(ControlState::from_json(&json!({"state": "pending"})), Some(ControlState::Pending));
        assert_eq!(ControlState::from_json(&json!({"state": "active"})), Some(ControlState::Active));
        assert_eq!(
            ControlState::from_json(&json!({"state": "ended", "reason": "denied"})),
            Some(ControlState::Ended("denied".into()))
        );
        assert_eq!(ControlState::from_json(&json!({"state": "weird"})), None);
    }
}
