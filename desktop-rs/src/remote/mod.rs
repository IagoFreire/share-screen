//! Remote control (docs/superpowers/specs/2026-12-18-controle-remoto-design.md): a
//! presenter lets one viewer drive their mouse and keyboard over the shared area.

pub mod event;

pub use event::{ControlState, RemoteInputEvent};
