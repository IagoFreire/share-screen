//! The relay: which address answers, and the login routes it already serves to the
//! Electron app (`/api/config`, `/api/desktop/login`, `/api/desktop/pair-login`).

use std::time::Duration;

use serde_json::{Value, json};

use crate::auth::Login;
use crate::relay::VoiceLocation;

/// A login code for another device (`PairCode`): good once, until `expires_at` (Unix ms).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCode {
    pub code: String,
    pub expires_at: i64,
}

/// What GET /api/desktop/voice said.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceLookup {
    /// `None`: in no voice channel.
    Found(Option<VoiceLocation>),
    SessionInvalid,
    /// Network or Discord trouble: keep showing the last known channel.
    Failed,
}

fn voice_url(origin: &str, fresh: bool) -> String {
    let query = if fresh { "?fresh=1" } else { "" };
    format!("{origin}/api/desktop/voice{query}")
}

#[derive(serde::Deserialize)]
struct VoiceBody {
    location: Option<VoiceLocation>,
}

/// Where the relay lives in production, best first: the bot served straight from home on
/// its own port, then the plain address the Cloudflare Tunnel serves.
const PRODUCTION_ORIGINS: [&str; 2] = [
    "https://share.iagofreire.dev:8443",
    "https://share.iagofreire.dev",
];
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// SCREENSHARE_SERVER points the app at exactly one relay (development).
pub fn origin_candidates() -> Vec<String> {
    match std::env::var("SCREENSHARE_SERVER") {
        Ok(value) if !value.trim().is_empty() => {
            vec![value.trim().trim_end_matches('/').to_owned()]
        }
        _ => PRODUCTION_ORIGINS
            .iter()
            .map(|origin| (*origin).to_owned())
            .collect(),
    }
}

#[derive(Clone)]
pub struct Server {
    http: reqwest::Client,
    origin: String,
}

impl Server {
    /// The first candidate that answers; all are asked at once, but an earlier one that
    /// answers wins. With none answering (the bot is down), the first is used.
    pub async fn pick(candidates: Vec<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .unwrap_or_default();
        let probes: Vec<_> = candidates
            .iter()
            .map(|origin| {
                let request = http
                    .get(format!("{origin}/api/config"))
                    .timeout(PROBE_TIMEOUT)
                    .send();
                tokio::spawn(async move {
                    request
                        .await
                        .is_ok_and(|response| response.status().is_success())
                })
            })
            .collect();
        let mut chosen = candidates.first().cloned().unwrap_or_default();
        for (origin, probe) in candidates.iter().zip(probes) {
            if probe.await.unwrap_or(false) {
                chosen = origin.clone();
                break;
            }
        }
        Self {
            http,
            origin: chosen,
        }
    }

    /// The relay's /lol socket.
    pub fn lol_socket_url(&self) -> String {
        format!("{}/lol", self.origin.replacen("http", "ws", 1))
    }

    /// The voice rooms' socket (server/src/voice).
    pub fn voice_socket_url(&self) -> String {
        format!("{}/voice", self.origin.replacen("http", "ws", 1))
    }

    /// The relay's /ws socket, where rooms and broadcasts live.
    pub fn relay_socket_url(&self) -> String {
        format!("{}/ws", self.origin.replacen("http", "ws", 1))
    }

    /// GET /api/desktop/voice: which Discord voice channel the session's user is in.
    /// `fresh` skips the relay's few-second cache (a relay without it ignores the query).
    pub async fn voice_lookup(&self, session: &str, fresh: bool) -> VoiceLookup {
        let response = self
            .http
            .get(voice_url(&self.origin, fresh))
            .bearer_auth(session)
            .send()
            .await;
        let Ok(response) = response else {
            return VoiceLookup::Failed;
        };
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return VoiceLookup::SessionInvalid;
        }
        // A failed lookup (503) says nothing about where the user is.
        if !response.status().is_success() {
            return VoiceLookup::Failed;
        }
        match response.json::<VoiceBody>().await {
            Ok(body) => VoiceLookup::Found(body.location),
            Err(_) => VoiceLookup::Failed,
        }
    }

    pub async fn client_id(&self) -> anyhow::Result<String> {
        let body: Value = self
            .http
            .get(format!("{}/api/config", self.origin))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        body["clientId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| anyhow::anyhow!("GET /api/config has no clientId"))
    }

    pub async fn exchange_login_code(&self, code: &str) -> anyhow::Result<Login> {
        let response = self
            .http
            .post(format!("{}/api/desktop/login", self.origin))
            .json(&json!({ "code": code }))
            .send()
            .await?;
        Ok(response.error_for_status()?.json().await?)
    }

    /// "Conectar celular": a 6-digit code the phone (or another Janja) logs in with, for
    /// this same account. The user is only how the phone shows the account.
    pub async fn pair_code(&self, login: &Login) -> anyhow::Result<PairCode> {
        let response = self
            .http
            .post(format!("{}/api/desktop/pair-code", self.origin))
            .bearer_auth(&login.session)
            .json(&json!({ "user": login.user }))
            .send()
            .await?;
        Ok(response.error_for_status()?.json().await?)
    }

    /// The address the phone opens, as the dialog writes it ("share.example:8443").
    pub fn host(&self) -> String {
        let without_scheme = self
            .origin
            .split_once("://")
            .map_or(self.origin.as_str(), |(_, rest)| rest);
        without_scheme.trim_end_matches('/').to_owned()
    }

    /// "Entrar com código": a code made by a logged-in Janja, the phone or the Activity.
    /// The error is a pt-BR message ready to show.
    pub async fn login_with_code(&self, typed: &str) -> Result<Login, String> {
        let code = normalize_code(typed).ok_or_else(|| "O código tem 6 números.".to_owned())?;
        let response = self
            .http
            .post(format!("{}/api/desktop/pair-login", self.origin))
            .json(&json!({ "code": code }))
            .send()
            .await
            .map_err(|_| "Sem conexão com o servidor. Tente de novo.".to_owned())?;
        match response.status().as_u16() {
            401 => Err("Código errado ou vencido. Gere outro e tente de novo.".into()),
            429 => Err("Muitas tentativas. Espere um minuto.".into()),
            status if !(200..300).contains(&status) => {
                Err("Não deu para entrar. Tente de novo.".into())
            }
            _ => response
                .json()
                .await
                .map_err(|_| "Não deu para entrar. Tente de novo.".to_owned()),
        }
    }
}

/// The 6 digits of a typed code ("123 456" too), or None.
pub fn normalize_code(typed: &str) -> Option<String> {
    let digits: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_digit())).then_some(digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_voice_lookup_asks_past_the_relay_cache() {
        assert_eq!(
            voice_url("https://a.dev", false),
            "https://a.dev/api/desktop/voice"
        );
        assert_eq!(
            voice_url("https://a.dev", true),
            "https://a.dev/api/desktop/voice?fresh=1"
        );
    }

    #[test]
    fn reads_a_six_digit_code_with_or_without_the_space() {
        assert_eq!(normalize_code("123 456").as_deref(), Some("123456"));
        assert_eq!(normalize_code(" 654321 ").as_deref(), Some("654321"));
        assert_eq!(normalize_code("12345"), None);
        assert_eq!(normalize_code("12a456"), None);
    }

    #[test]
    fn turns_the_origin_into_the_lol_socket() {
        let server = Server {
            http: reqwest::Client::new(),
            origin: "https://share.example:8443".into(),
        };
        assert_eq!(server.lol_socket_url(), "wss://share.example:8443/lol");
        assert_eq!(server.host(), "share.example:8443");
    }
}
