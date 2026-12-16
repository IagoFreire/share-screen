//! "Entrar com Discord": Discord's consent page opens in the user's own browser (already
//! logged in there), and its redirect lands on a loopback port this app listens on only
//! for the duration of the login. The code is handed to the relay, which holds the client
//! secret and returns a signed session. A port of `desktop/src/main/auth/loopbackLogin.ts`.

use std::time::Duration;

use base64::Engine;
use rand::RngExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use super::Login;
use crate::server::Server;

/// Must match the redirect registered in the Developer Portal and the server's DESKTOP_REDIRECT_URI.
pub const LOGIN_PORT: u16 = 53134;
/// Long enough to read the consent page and log in to Discord in the browser first.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const STATE_BYTES: usize = 24;
const MAX_REQUEST: usize = 8 * 1024;

pub fn authorize_url(client_id: &str, state: &str, port: u16) -> String {
    let mut url = url::Url::parse("https://discord.com/oauth2/authorize").expect("constant URL");
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("scope", "identify")
        .append_pair("redirect_uri", &format!("http://127.0.0.1:{port}/callback"))
        .append_pair("state", state);
    url.into()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    /// Wrong state (another page trying to inject a code), denied, or no code.
    Refused,
}

/// Reads Discord's redirect. The state check is what stops another page from injecting a code.
pub fn parse_callback(target: &str, expected_state: &str) -> Callback {
    let Ok(url) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Callback::Refused;
    };
    let param = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if param("state").as_deref() != Some(expected_state) || param("error").is_some() {
        return Callback::Refused;
    }
    param("code")
        .filter(|code| !code.is_empty())
        .map_or(Callback::Refused, Callback::Code)
}

fn browser_page(title: &str, message: &str) -> String {
    let body = format!(
        "<!doctype html><html lang=\"pt-BR\"><meta charset=\"utf-8\"><title>Janja</title>\
<body style=\"margin:0;display:grid;place-items:center;height:100vh;background:#313338;color:#f2f3f5;font-family:'Segoe UI',system-ui,sans-serif\">\
<main style=\"text-align:center\"><h1 style=\"font-size:22px\">{title}</h1><p style=\"color:#b5bac1\">{message}</p></main></body></html>"
    );
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The request line's target ("/callback?code=..."), from the first bytes of a request.
fn request_target(head: &str) -> Option<&str> {
    let mut parts = head.lines().next()?.split_whitespace();
    (parts.next()? == "GET").then(|| parts.next()).flatten()
}

async fn wait_for_code(listener: TcpListener, state: String) -> Result<String, String> {
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            continue;
        };
        let mut buffer = vec![0; MAX_REQUEST];
        let read = stream.read(&mut buffer).await.unwrap_or(0);
        let head = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let Some(target) = request_target(&head).filter(|target| target.starts_with("/callback"))
        else {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        };
        return match parse_callback(target, &state) {
            Callback::Code(code) => {
                let _ = stream
                    .write_all(browser_page("Pronto!", "Pode voltar para a Janja.").as_bytes())
                    .await;
                Ok(code)
            }
            Callback::Refused => {
                let page =
                    browser_page("Login cancelado", "Volte para a Janja para tentar de novo.");
                let _ = stream.write_all(page.as_bytes()).await;
                Err("Login cancelado.".into())
            }
        };
    }
}

/// Opens Discord in the browser and waits for its redirect; the error is a pt-BR message.
/// Dropping `cancel`'s sender (or sending on it) gives up.
pub async fn login_with_discord(
    server: &Server,
    cancel: oneshot::Receiver<()>,
) -> Result<Login, String> {
    let listener = TcpListener::bind(("127.0.0.1", LOGIN_PORT)).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::AddrInUse {
            format!("A porta {LOGIN_PORT} está em uso. Feche outro login em andamento e tente de novo.")
        } else {
            "Não foi possível iniciar o login. Tente de novo.".to_owned()
        }
    })?;

    let mut state_bytes = [0u8; STATE_BYTES];
    rand::rng().fill(&mut state_bytes);
    let state = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(state_bytes);

    let client_id = server.client_id().await.map_err(|_| {
        "Não foi possível abrir o login do Discord. Verifique a conexão.".to_owned()
    })?;
    open::that_detached(authorize_url(&client_id, &state, LOGIN_PORT))
        .map_err(|_| "Não foi possível abrir o navegador. Tente de novo.".to_owned())?;

    let code = tokio::select! {
        result = wait_for_code(listener, state) => result?,
        () = tokio::time::sleep(LOGIN_TIMEOUT) => return Err("O login não foi concluído. Tente de novo.".into()),
        _ = cancel => return Err("Login cancelado.".into()),
    };
    server
        .exchange_login_code(&code)
        .await
        .map_err(|_| "Não foi possível entrar com o Discord. Tente de novo.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_discord_consent_url() {
        let url = authorize_url("123", "abc", 53134);
        assert!(url.starts_with("https://discord.com/oauth2/authorize?client_id=123"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A53134%2Fcallback"));
        assert!(url.contains("scope=identify"));
    }

    #[test]
    fn takes_the_code_only_with_the_right_state() {
        assert_eq!(
            parse_callback("/callback?code=xyz&state=s1", "s1"),
            Callback::Code("xyz".into())
        );
        assert_eq!(
            parse_callback("/callback?code=xyz&state=evil", "s1"),
            Callback::Refused
        );
        assert_eq!(
            parse_callback("/callback?error=access_denied&state=s1", "s1"),
            Callback::Refused
        );
        assert_eq!(
            parse_callback("/callback?state=s1", "s1"),
            Callback::Refused
        );
    }

    #[test]
    fn reads_the_request_target() {
        assert_eq!(
            request_target("GET /callback?code=1 HTTP/1.1\r\nHost: x"),
            Some("/callback?code=1")
        );
        assert_eq!(request_target("POST /callback HTTP/1.1"), None);
    }
}
