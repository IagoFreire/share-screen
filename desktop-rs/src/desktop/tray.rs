//! The notification-area icon (appTray.ts + tray.ts): open the window, end a broadcast,
//! or quit; and the red "ao vivo" dot over the app icon while live.

use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const APP_NAME: &str = "Janja";
const ICON_PIXELS: u32 = 32;

const OPEN_ID: &str = "open";
const END_LIVE_ID: &str = "end-live";
const QUIT_ID: &str = "quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    EndLive,
    Quit,
}

/// What closing the window does (`decideCloseAction`): mid-broadcast it tucks into the
/// tray so the live goes on; "Sair" (or quitting Windows) closes for real.
pub fn hides_to_tray(live: bool, quitting: bool) -> bool {
    live && !quitting
}

const LIVE_RED: [u8; 3] = [0xf2, 0x3f, 0x43];
/// Geometry on a 32-unit grid, scaled to the icon's size.
const BADGE_CENTER: f64 = 25.0;
const BADGE_RADIUS: f64 = 6.0;
/// Transparent gap around the badge so it reads against the icon.
const BADGE_GAP: f64 = 1.5;

/// A copy of `icon` (square RGBA) with the red dot in its bottom-right corner when `live`.
pub fn with_live_badge(icon: &[u8], size: u32, live: bool) -> Vec<u8> {
    let mut bitmap = icon.to_vec();
    if !live {
        return bitmap;
    }
    let scale = f64::from(size) / 32.0;
    for y in 0..size {
        for x in 0..size {
            let dx = (f64::from(x) + 0.5) / scale - BADGE_CENTER;
            let dy = (f64::from(y) + 0.5) / scale - BADGE_CENTER;
            let distance = dx.hypot(dy);
            if distance > BADGE_RADIUS + BADGE_GAP {
                continue;
            }
            let offset = ((y * size + x) * 4) as usize;
            let pixel = if distance <= BADGE_RADIUS {
                [LIVE_RED[0], LIVE_RED[1], LIVE_RED[2], 255]
            } else {
                [0; 4]
            };
            bitmap[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    bitmap
}

/// janja.png at tray size, RGBA.
fn base_icon(png: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let small = image::imageops::resize(
        &image,
        ICON_PIXELS,
        ICON_PIXELS,
        image::imageops::FilterType::Lanczos3,
    );
    Some(small.into_raw())
}

pub struct AppTray {
    icon: TrayIcon,
    end_live: MenuItem,
    base: Option<Vec<u8>>,
    live: bool,
}

impl AppTray {
    /// On the window's thread (it pumps the tray's messages). Commands wake `ctx`.
    pub fn create(ctx: &egui::Context, png: &[u8]) -> Option<(Self, Receiver<TrayCommand>)> {
        let open = MenuItem::with_id(OPEN_ID, format!("Abrir {APP_NAME}"), true, None);
        let end_live = MenuItem::with_id(END_LIVE_ID, "Encerrar transmissão", false, None);
        let quit = MenuItem::with_id(QUIT_ID, "Sair", true, None);
        let menu = Menu::with_items(&[&open, &end_live, &PredefinedMenuItem::separator(), &quit])
            .map_err(|error| eprintln!("The tray menu failed: {error}"))
            .ok()?;

        let (sender, receiver) = mpsc::channel();
        let clicks = sender.clone();
        let wake = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = clicks.send(TrayCommand::Open);
                wake.request_repaint();
            }
        }));
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let command = match event.id().as_ref() {
                OPEN_ID => TrayCommand::Open,
                END_LIVE_ID => TrayCommand::EndLive,
                QUIT_ID => TrayCommand::Quit,
                _ => return,
            };
            let _ = sender.send(command);
            wake.request_repaint();
        })));

        let base = base_icon(png);
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(APP_NAME)
            .with_icon(tray_image(base.as_deref(), false)?)
            .build()
            .map_err(|error| eprintln!("The tray icon failed: {error}"))
            .ok()?;
        Some((
            Self {
                icon,
                end_live,
                base,
                live: false,
            },
            receiver,
        ))
    }

    /// The badge, the tooltip and "Encerrar transmissão" follow the live.
    pub fn set_live(&mut self, live: bool) {
        if live == self.live {
            return;
        }
        self.live = live;
        self.end_live.set_enabled(live);
        let tooltip = if live {
            format!("{APP_NAME} — ao vivo")
        } else {
            APP_NAME.to_owned()
        };
        let _ = self.icon.set_tooltip(Some(tooltip));
        if let Some(image) = tray_image(self.base.as_deref(), live) {
            let _ = self.icon.set_icon(Some(image));
        }
    }
}

fn tray_image(base: Option<&[u8]>, live: bool) -> Option<tray_icon::Icon> {
    // An unreadable icon: an empty one beats no tray at all.
    let blank = vec![0; (ICON_PIXELS * ICON_PIXELS * 4) as usize];
    let pixels = with_live_badge(base.unwrap_or(&blank), ICON_PIXELS, live);
    tray_icon::Icon::from_rgba(pixels, ICON_PIXELS, ICON_PIXELS)
        .map_err(|error| eprintln!("The tray image failed: {error}"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(bitmap: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * size + x) * 4) as usize;
        bitmap[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn closing_mid_broadcast_hides_to_the_tray() {
        assert!(hides_to_tray(true, false));
        assert!(!hides_to_tray(true, true));
        assert!(!hides_to_tray(false, false));
    }

    #[test]
    fn leaves_the_icon_alone_when_not_live() {
        let icon = vec![7u8; 32 * 32 * 4];
        assert_eq!(with_live_badge(&icon, 32, false), icon);
    }

    #[test]
    fn paints_a_red_dot_with_a_clear_ring_in_the_corner() {
        let icon = vec![200u8; 32 * 32 * 4];
        let live = with_live_badge(&icon, 32, true);
        assert_eq!(pixel(&live, 32, 25, 25), [0xf2, 0x3f, 0x43, 255]);
        assert_eq!(pixel(&live, 32, 25, 18), [0, 0, 0, 0]);
        assert_eq!(pixel(&live, 32, 2, 2), [200; 4]);
    }

    #[test]
    fn scales_the_badge_with_the_icon() {
        let icon = vec![200u8; 64 * 64 * 4];
        let live = with_live_badge(&icon, 64, true);
        assert_eq!(pixel(&live, 64, 50, 50), [0xf2, 0x3f, 0x43, 255]);
        assert_eq!(pixel(&live, 64, 20, 20), [200; 4]);
    }
}
