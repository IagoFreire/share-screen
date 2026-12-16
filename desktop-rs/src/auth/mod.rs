//! Logging in: with Discord in the browser (loopback.rs) or with a 6-digit code from the
//! Activity, the phone or another Janja (server.rs), kept between launches (store.rs).

pub mod loopback;
pub mod store;

use serde::{Deserialize, Serialize};

/// The Discord account, as the relay returns it (`DesktopUser` in shared/src/protocol.ts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub username: String,
    pub global_name: Option<String>,
    pub avatar_url: Option<String>,
}

impl User {
    /// The name people see: the display name when there is one.
    pub fn display_name(&self) -> &str {
        self.global_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.username)
    }
}

/// What the app remembers after a login (`StoredLogin`, and the relay's `DesktopLoginResponse`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub session: String,
    pub user: User,
}
