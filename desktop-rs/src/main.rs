//! Janja, the PC app, in pure Rust. See PLAN.md for what is here and what comes next.

// A windowed app: no console window behind it in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auth;
mod broadcast;
mod desktop;
mod lol;
mod paths;
mod place;
mod player;
mod relay;
mod server;
mod sidebar;
mod ui;
mod update;
mod voice;
mod vote_memory;

use std::sync::Arc;

use eframe::egui;

const JANJA_PNG: &[u8] = include_bytes!("../assets/janja.png");

fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(JANJA_PNG).unwrap_or_default()
}

const WINDOW_SIZE: [f32; 2] = [1100.0, 720.0];
const MIN_WINDOW_SIZE: [f32; 2] = [720.0, 480.0];

fn main() -> anyhow::Result<()> {
    let paths = paths::Paths::from_env()?;
    // Network work (relay, League client, login) runs here; the window runs on the main thread.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();

    // A second launch (the shortcut again, a janja:// link) goes to the running copy.
    let args: Vec<String> = std::env::args().collect();
    let launches = match desktop::instance::claim(&handle, args.clone()) {
        desktop::instance::Claim::First(launches) => launches,
        desktop::instance::Claim::HandedOver => return Ok(()),
    };
    desktop::install::claim_app_id();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Janja")
            .with_inner_size(WINDOW_SIZE)
            .with_min_inner_size(MIN_WINDOW_SIZE)
            // The title bar is the app's own (shell.ts's titleBar), like the Electron window.
            .with_decorations(false)
            .with_icon(Arc::new(window_icon())),
        ..Default::default()
    };
    eframe::run_native(
        "Janja",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::JanjaApp::new(
                cc, handle, paths, launches, &args,
            )))
        }),
    )
    .map_err(|error| anyhow::anyhow!("the window failed: {error}"))?;

    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    Ok(())
}
