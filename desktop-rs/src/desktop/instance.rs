//! One copy running (`requestSingleInstanceLock`): the first copy listens on a named
//! pipe; a later launch (a click on the shortcut, a `janja://` link) hands its arguments
//! to it and quits, and the running window comes to the front.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};

use eframe::egui;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
use tokio::runtime::Handle;

/// More than any command line; a bigger message is cut here.
const MAX_MESSAGE_BYTES: u64 = 64 * 1024;

/// Another launch's arguments, for the running copy.
pub struct Launches {
    receiver: Receiver<Vec<String>>,
    window: Arc<OnceLock<egui::Context>>,
}

impl Launches {
    /// The window to wake when another launch arrives.
    pub fn attach(&self, ctx: &egui::Context) {
        let _ = self.window.set(ctx.clone());
    }

    /// Launches since the last call, oldest first.
    pub fn take(&self) -> Vec<Vec<String>> {
        self.receiver.try_iter().collect()
    }
}

pub enum Claim {
    /// This is the only copy: run, and follow later launches.
    First(Launches),
    /// Another copy got these arguments; this one should quit.
    HandedOver,
}

/// Per Windows user, so two people on one PC each get their own Janja.
fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!(r"\\.\pipe\janja-rs-{user}")
}

pub fn claim(runtime: &Handle, args: Vec<String>) -> Claim {
    let name = pipe_name();
    let first = {
        let _guard = runtime.enter();
        ServerOptions::new().first_pipe_instance(true).create(&name)
    };
    match first {
        Ok(server) => {
            let (sender, receiver) = mpsc::channel();
            let window = Arc::new(OnceLock::<egui::Context>::new());
            let wake = Arc::clone(&window);
            runtime.spawn(async move {
                let mut server = server;
                loop {
                    if server.connect().await.is_ok() {
                        let mut bytes = Vec::new();
                        let read = (&mut server)
                            .take(MAX_MESSAGE_BYTES)
                            .read_to_end(&mut bytes)
                            .await;
                        if read.is_ok()
                            && let Ok(args) = serde_json::from_slice::<Vec<String>>(&bytes)
                        {
                            let _ = sender.send(args);
                            if let Some(ctx) = wake.get() {
                                ctx.request_repaint();
                            }
                        }
                    }
                    server = match ServerOptions::new().create(&name) {
                        Ok(next) => next,
                        Err(error) => {
                            eprintln!("The launch pipe failed: {error}");
                            return;
                        }
                    };
                }
            });
            Claim::First(Launches { receiver, window })
        }
        Err(_) if hand_over(runtime, &name, &args) => Claim::HandedOver,
        // The pipe is taken but nobody answers: run anyway, without following launches.
        Err(_) => {
            let (_, receiver) = mpsc::channel();
            Claim::First(Launches {
                receiver,
                window: Arc::default(),
            })
        }
    }
}

/// How often, and how far apart, the running copy's pipe is tried while it is busy.
const OPEN_ATTEMPTS: u32 = 20;
const OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

/// Sends `args` to the running copy, and lets it take the foreground.
fn hand_over(runtime: &Handle, name: &str, args: &[String]) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: no pointers involved.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let message = serde_json::to_vec(args).unwrap_or_default();
    let sent: std::io::Result<()> = runtime.block_on(async {
        let mut attempt = 0;
        let mut client = loop {
            match ClientOptions::new().open(name) {
                Ok(client) => break client,
                Err(error) if attempt + 1 >= OPEN_ATTEMPTS => return Err(error),
                Err(_) => {
                    attempt += 1;
                    tokio::time::sleep(OPEN_RETRY).await;
                }
            }
        };
        client.write_all(&message).await?;
        client.shutdown().await
    });
    match sent {
        Ok(()) => true,
        Err(error) => {
            eprintln!("Handing the launch to the running Janja failed: {error}");
            false
        }
    }
}
