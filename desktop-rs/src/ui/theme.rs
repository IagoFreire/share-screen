//! desktop.css's `:root` tokens and its Segoe UI type, for egui.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Visuals};

pub const BG_DEEP: Color32 = Color32::from_rgb(0x1e, 0x1f, 0x22);
pub const BG_RAIL: Color32 = BG_DEEP;
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
pub const BG_MAIN: Color32 = Color32::from_rgb(0x31, 0x33, 0x38);
pub const BG_RAISED: Color32 = Color32::from_rgb(0x38, 0x3a, 0x40);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x35, 0x37, 0x3c);
pub const BG_ACTIVE: Color32 = Color32::from_rgb(0x40, 0x42, 0x49);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x23, 0x24, 0x28);
pub const BLURPLE: Color32 = Color32::from_rgb(0x58, 0x65, 0xf2);
pub const BLURPLE_HOVER: Color32 = Color32::from_rgb(0x47, 0x52, 0xc4);
/// rgba(88, 101, 242, 0.16), premultiplied.
pub const BLURPLE_SOFT: Color32 = Color32::from_rgba_premultiplied(14, 16, 39, 41);
pub const GREEN: Color32 = Color32::from_rgb(0x23, 0xa5, 0x5a);
pub const RED: Color32 = Color32::from_rgb(0xf2, 0x3f, 0x43);
/// `--desk-red-hover`, pressed.
pub const RED_ACTIVE: Color32 = Color32::from_rgb(0xda, 0x37, 0x3c);
pub const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf3, 0xf5);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xb5, 0xba, 0xc1);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x80, 0x84, 0x8e);
/// `.desk-login-error`.
pub const ERROR: Color32 = Color32::from_rgb(0xfa, 0x77, 0x7c);
/// `.desk-winbtn.is-close:hover`.
pub const CLOSE_RED: Color32 = Color32::from_rgb(0xe8, 0x11, 0x23);

pub const TITLEBAR_HEIGHT: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Semibold,
    Bold,
}

const SEMIBOLD: &str = "semibold";
const BOLD: &str = "bold";
/// The poll's `--poll-serif` (Georgia, bold) and its urna "FIM" (Arial Black).
const SERIF_BOLD: &str = "serif-bold";
const BLACK: &str = "black";

pub fn serif_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SERIF_BOLD.into()))
}

pub fn black(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BLACK.into()))
}

pub fn font(size: f32, weight: Weight) -> FontId {
    let family = match weight {
        Weight::Regular => FontFamily::Proportional,
        Weight::Semibold => FontFamily::Name(SEMIBOLD.into()),
        Weight::Bold => FontFamily::Name(BOLD.into()),
    };
    FontId::new(size, family)
}

/// Tried in order after Segoe UI for glyphs it does not have.
const WINDOWS_FALLBACK_FONTS: &[&str] = &[
    "seguisym.ttf",
    "seguiemj.ttf",
    "seguihis.ttf",
    "l_10646.ttf",
    "micross.ttf",
    "Nirmala.ttc",
    "malgun.ttf",
    "YuGothR.ttc",
    "msyh.ttc",
];

/// Windows' own fonts, as `--desk-font` asks; egui's bundled ones stay as fallbacks
/// (emoji included), and stand in alone if a file is missing.
fn system_font(file: &str) -> Option<FontData> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let path = std::path::Path::new(&windows).join("Fonts").join(file);
    std::fs::read(path).ok().map(FontData::from_owned)
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Names on Discord are full of symbols, emoji and other scripts that Segoe UI lacks;
    // Chromium reaches for these same Windows fonts before giving up on a glyph.
    let mut fallbacks = Vec::new();
    for file in WINDOWS_FALLBACK_FONTS {
        if let Some(data) = system_font(file) {
            fonts.font_data.insert((*file).to_owned(), Arc::new(data));
            fallbacks.push((*file).to_owned());
        }
    }
    fallbacks.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    let faces = [
        ("segoe-regular", "segoeui.ttf", FontFamily::Proportional),
        (
            "segoe-semibold",
            "seguisb.ttf",
            FontFamily::Name(SEMIBOLD.into()),
        ),
        ("segoe-bold", "segoeuib.ttf", FontFamily::Name(BOLD.into())),
        (
            "georgia-bold",
            "georgiab.ttf",
            FontFamily::Name(SERIF_BOLD.into()),
        ),
        ("arial-black", "ariblk.ttf", FontFamily::Name(BLACK.into())),
    ];
    for (name, file, family) in faces {
        let mut chain = fallbacks.clone();
        if let Some(data) = system_font(file) {
            fonts.font_data.insert(name.to_owned(), Arc::new(data));
            chain.insert(0, name.to_owned());
        }
        fonts.families.insert(family, chain);
    }
    if let Some(data) = system_font("consola.ttf") {
        fonts
            .font_data
            .insert("consolas".to_owned(), Arc::new(data));
        if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
            mono.insert(0, "consolas".to_owned());
        }
    }
    // The stats panel shows ✓ and ✗, which Consolas and Hack lack.
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        for name in &fallbacks {
            if !mono.contains(name) {
                mono.push(name.clone());
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_DEEP;
    visuals.window_fill = BG_MAIN;
    visuals.extreme_bg_color = BG_DEEP;
    visuals.selection.bg_fill = BLURPLE;
    visuals.override_text_color = Some(TEXT);
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(0.0, 0.0);
        style.interaction.tooltip_delay = 0.4;
    });
}
