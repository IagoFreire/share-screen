//! Remote control (docs/superpowers/specs/2026-12-18-controle-remoto-design.md): a
//! presenter lets one viewer drive their mouse and keyboard over the shared area.

pub mod area;
pub mod capture;
pub mod consent;
pub mod event;
pub mod gate;
pub mod injector;
pub mod keys;
pub mod panic_key;

pub use event::{ControlState, RemoteInputEvent};
