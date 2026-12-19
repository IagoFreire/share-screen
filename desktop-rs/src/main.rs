//! Janja, the PC app, in pure Rust. See PLAN.md for what is here and what comes next.

// A windowed app: no console window behind it in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auth;
mod broadcast;
mod compress;
mod desktop;
mod lol;
mod paths;
mod place;
mod player;
mod relay;
mod remote;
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
        wgpu_options: graphics_options(),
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

/// DirectX 12 only (wgpu would otherwise also load the Vulkan and OpenGL drivers to compare
/// them), with the allocator set to small blocks: by default it maps 64–128 MB of video
/// memory at a time, which a window of panels and one video never fills.
fn graphics_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
    let device = Arc::clone(&setup.device_descriptor);
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut descriptor = device(adapter);
        descriptor.memory_hints = eframe::wgpu::MemoryHints::MemoryUsage;
        descriptor
    });
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}
