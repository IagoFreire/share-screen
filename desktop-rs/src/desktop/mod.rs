//! What the app does with Windows itself (the Electron main process's part): one copy
//! running, `janja://` links, the tray, notifications, and knowing it was installed.

pub mod deep_link;
pub mod electron_import;
pub mod install;
pub mod instance;
pub mod toast;
pub mod tray;
