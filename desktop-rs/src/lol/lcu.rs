//! The League client's local API (LCU). The client writes a "lockfile" with the port and
//! password of an HTTPS server on 127.0.0.1, with a self-signed certificate.

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use serde_json::Value;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const PRODUCT_SETTINGS: &str =
    "Riot Games/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml";
const DEFAULT_INSTALL_DIR: &str = "C:/Riot Games/League of Legends";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub port: u16,
    pub password: String,
}

/// `LeagueClient:<pid>:<port>:<password>:https`, or None for anything else.
pub fn parse_lockfile(content: &str) -> Option<Credentials> {
    let mut parts = content.trim().split(':');
    let name = parts.next()?;
    let _pid = parts.next()?;
    let port: u16 = parts.next()?.parse().ok()?;
    let password = parts.next()?;
    (name == "LeagueClient" && port > 0 && !password.is_empty()).then(|| Credentials {
        port,
        password: password.to_owned(),
    })
}

/// The install folder as Riot's installer records it.
pub fn parse_install_path(yaml: &str) -> Option<String> {
    yaml.lines().find_map(|line| {
        let rest = line.strip_prefix("product_install_full_path:")?;
        let value = rest.trim().trim_matches('"').trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn install_directories() -> Vec<PathBuf> {
    let program_data = std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:/ProgramData".into());
    let recorded = std::fs::read_to_string(Path::new(&program_data).join(PRODUCT_SETTINGS))
        .ok()
        .and_then(|yaml| parse_install_path(&yaml));
    [
        std::env::var("LOL_INSTALL_DIR").ok(),
        recorded,
        Some(DEFAULT_INSTALL_DIR.into()),
    ]
    .into_iter()
    .flatten()
    .map(PathBuf::from)
    .collect()
}

/// None while the League client is closed (no lockfile).
pub fn find_credentials() -> Option<Credentials> {
    install_directories().into_iter().find_map(|dir| {
        let content = std::fs::read_to_string(dir.join("lockfile")).ok()?;
        parse_lockfile(&content)
    })
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub body: Value,
}

/// One League client's API. Keeps its connections open: the client is asked several
/// times a second, and a new TLS handshake each time costs us and the client.
#[derive(Clone)]
pub struct Lcu {
    http: reqwest::Client,
    base: String,
    authorization: String,
    credentials: Credentials,
}

impl Lcu {
    pub fn new(credentials: Credentials) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            // The client's certificate is self-signed. Loopback only, never a remote host.
            .danger_accept_invalid_certs(true)
            .timeout(REQUEST_TIMEOUT)
            .pool_max_idle_per_host(4)
            .build()?;
        let token = base64::engine::general_purpose::STANDARD
            .encode(format!("riot:{}", credentials.password));
        Ok(Self {
            http,
            base: format!("https://127.0.0.1:{}", credentials.port),
            authorization: format!("Basic {token}"),
            credentials,
        })
    }

    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    pub async fn request(
        &self,
        method: reqwest::Method,
        api_path: &str,
        body: Option<&Value>,
    ) -> anyhow::Result<Response> {
        let mut request = self
            .http
            .request(method, format!("{}{api_path}", self.base))
            .header("Authorization", &self.authorization)
            .header("Accept", "application/json");
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok(Response { status, body })
    }

    /// The body of a 200 answer, Null for anything else.
    pub async fn get(&self, api_path: &str) -> Value {
        match self.request(reqwest::Method::GET, api_path, None).await {
            Ok(response) if response.status == 200 => response.body,
            _ => Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_port_and_password() {
        assert_eq!(
            parse_lockfile("LeagueClient:100:54321:secret:https"),
            Some(Credentials {
                port: 54321,
                password: "secret".into()
            })
        );
    }

    #[test]
    fn rejects_anything_else() {
        assert_eq!(parse_lockfile("garbage"), None);
        assert_eq!(parse_lockfile("Other:1:2:x:https"), None);
    }

    #[test]
    fn reads_the_install_folder_riot_records() {
        let yaml = "a: 1\nproduct_install_full_path: \"D:/Riot Games/League of Legends\"\n";
        assert_eq!(
            parse_install_path(yaml).as_deref(),
            Some("D:/Riot Games/League of Legends")
        );
    }
}
