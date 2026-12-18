//! Small pieces every screen draws: icons (shell.ts's ICONS), avatars (dom.ts), the
//! "AO VIVO" badge, and text placed by hand.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Image, Pos2, Rect, Stroke, Ui, Vec2, pos2,
};

use super::theme::{self, Weight};

/// shell.ts's ICONS, painted white so a tint gives them any color (`currentColor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Speaker,
    Screen,
    Logout,
    Phone,
    Minimize,
    Maximize,
    Close,
    Leave,
    Refresh,
    Video,
    VideoOff,
    Volume,
    Muted,
    FullscreenEnter,
    FullscreenExit,
    Idle,
    Bell,
    EndStream,
    Seen,
    Hidden,
    People,
    Mic,
    MicOff,
    Headset,
    HeadsetOff,
    Hangup,
    Chevron,
    Plus,
    Wave,
    Power,
    Trash,
    VoiceRoom,
    Check,
    Dropdown,
    Download,
    PictureInPicture,
    Compress,
}

impl Icon {
    fn uri(self) -> &'static str {
        match self {
            Self::Speaker => "bytes://icon-speaker.svg",
            Self::Screen => "bytes://icon-screen.svg",
            Self::Logout => "bytes://icon-logout.svg",
            Self::Phone => "bytes://icon-phone.svg",
            Self::Minimize => "bytes://icon-minimize.svg",
            Self::Maximize => "bytes://icon-maximize.svg",
            Self::Close => "bytes://icon-close.svg",
            Self::Leave => "bytes://icon-leave.svg",
            Self::Refresh => "bytes://icon-refresh.svg",
            Self::Video => "bytes://icon-video.svg",
            Self::VideoOff => "bytes://icon-videooff.svg",
            Self::Volume => "bytes://icon-volume.svg",
            Self::Muted => "bytes://icon-muted.svg",
            Self::FullscreenEnter => "bytes://icon-fullscreenenter.svg",
            Self::FullscreenExit => "bytes://icon-fullscreenexit.svg",
            Self::Idle => "bytes://icon-idle.svg",
            Self::Bell => "bytes://icon-bell.svg",
            Self::EndStream => "bytes://icon-endstream.svg",
            Self::Seen => "bytes://icon-seen.svg",
            Self::Hidden => "bytes://icon-hidden.svg",
            Self::People => "bytes://icon-people.svg",
            Self::Mic => "bytes://icon-vc-mic.svg",
            Self::MicOff => "bytes://icon-vc-micoff.svg",
            Self::Headset => "bytes://icon-vc-headset.svg",
            Self::HeadsetOff => "bytes://icon-vc-headsetoff.svg",
            Self::Hangup => "bytes://icon-vc-hangup.svg",
            Self::Chevron => "bytes://icon-vc-chevron.svg",
            Self::Plus => "bytes://icon-vc-plus.svg",
            Self::Wave => "bytes://icon-vc-wave.svg",
            Self::Power => "bytes://icon-vc-power.svg",
            Self::Trash => "bytes://icon-vc-trash.svg",
            Self::VoiceRoom => "bytes://icon-vc-speaker.svg",
            Self::Check => "bytes://icon-vc-check.svg",
            Self::Dropdown => "bytes://icon-vc-dropdown.svg",
            Self::Download => "bytes://icon-download.svg",
            Self::PictureInPicture => "bytes://icon-pip.svg",
            Self::Compress => "bytes://icon-compress.svg",
        }
    }

    fn svg(self) -> &'static str {
        match self {
            Self::Speaker => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M11.4 3.2a1 1 0 0 1 1.6.8v16a1 1 0 0 1-1.6.8L6.7 17H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2h2.7l4.7-3.8zM15.5 8.5a1 1 0 0 1 1.4 0 5 5 0 0 1 0 7 1 1 0 0 1-1.4-1.4 3 3 0 0 0 0-4.2 1 1 0 0 1 0-1.4zm2.8-2.8a1 1 0 0 1 1.4 0 9 9 0 0 1 0 12.6 1 1 0 0 1-1.4-1.4 7 7 0 0 0 0-9.8 1 1 0 0 1 0-1.4z"/></svg>"##
            }
            Self::Screen => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M4 4h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-6v2h3v2H7v-2h3v-2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zm0 2v10h16V6H4z"/></svg>"##
            }
            Self::Logout => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M10 3h9a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-9v-2h9V5h-9V3zm1.6 4.4L13 6l6 6-6 6-1.4-1.4 3.6-3.6H3v-2h12.2l-3.6-3.6z" transform="matrix(-1 0 0 1 24 0)"/></svg>"##
            }
            Self::Phone => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M8 1h8a2 2 0 0 1 2 2v18a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V3a2 2 0 0 1 2-2zm0 3v14h8V4H8zm4 15.2a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4z"/></svg>"##
            }
            Self::Minimize => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><rect x="1" y="5.5" width="10" height="1" fill="#fff"/></svg>"##
            }
            Self::Maximize => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><rect x="1.5" y="1.5" width="9" height="9" fill="none" stroke="#fff"/></svg>"##
            }
            Self::Close => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M1.5 1.5l9 9m0-9-9 9" stroke="#fff" stroke-width="1.1"/></svg>"##
            }
            Self::Leave => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M21 3H3c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h18c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2zm0 16H3V5h18v14zM9.41 15.95 12 13.36l2.59 2.59L16 14.54l-2.59-2.59L16 9.36l-1.41-1.41L12 10.54 9.41 7.95 8 9.36l2.59 2.59L8 14.54z"/></svg>"##
            }
            Self::Refresh => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M17.65 6.35A7.96 7.96 0 0 0 12 4a8 8 0 1 0 7.73 10h-2.08A6 6 0 1 1 12 6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z"/></svg>"##
            }
            Self::Video => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M17 10.5V7a1 1 0 0 0-1-1H4a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-3.5l4 4v-11l-4 4Z"/></svg>"##
            }
            Self::VideoOff => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path opacity="0.45" d="M17 10.5V7a1 1 0 0 0-1-1H4a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-3.5l4 4v-11l-4 4Z"/><line x1="2" y1="2" x2="22" y2="22" stroke="#fff" stroke-width="2"/></svg>"##
            }
            Self::Volume => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M3 10v4h4l5 5V5L7 10H3z"/><path d="M14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77zM16.5 12c0-1.77-1.02-3.29-2.5-4.03v8.06c1.48-.74 2.5-2.26 2.5-4.03z"/></svg>"##
            }
            Self::Muted => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M4.27 3 3 4.27 7.73 9H3v6h4l5 5v-6.73l4.25 4.25c-.67.52-1.42.93-2.25 1.18v2.06c1.38-.31 2.63-.95 3.69-1.81L19.73 21 21 19.73 4.27 3zM12 4l-1.88 1.88L12 7.76V4zM19 12c0 .94-.2 1.82-.54 2.64l1.51 1.51C20.63 14.91 21 13.5 21 12c0-4.28-2.99-7.86-7-8.77v2.06c2.89.86 5 3.54 5 6.71z"/></svg>"##
            }
            Self::FullscreenEnter => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M7 14H5v5h5v-2H7v-3zM5 10h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z"/></svg>"##
            }
            Self::FullscreenExit => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M5 16h3v3h2v-5H5v2zm3-8H5v2h5V5H8v3zm6 11h2v-3h3v-2h-5v5zm2-11V5h-2v5h5V8h-3z"/></svg>"##
            }
            Self::Idle => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M21 3H3c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h5v2h8v-2h5c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2zm0 14H3V5h18v12z"/></svg>"##
            }
            Self::Bell => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M12 22c1.1 0 2-.9 2-2h-4a2 2 0 0 0 2 2zm6-6v-5c0-3.07-1.64-5.64-4.5-6.32V4a1.5 1.5 0 0 0-3 0v.68C7.63 5.36 6 7.92 6 11v5l-2 2v1h16v-1l-2-2z"/></svg>"##
            }
            Self::EndStream => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round"><path d="M12 3v9"/><path d="M6.8 6.8a8 8 0 1 0 10.4 0"/></svg>"##
            }
            Self::Seen => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M12 4.5C7 4.5 2.73 7.61 1 12c1.73 4.39 6 7.5 11 7.5s9.27-3.11 11-7.5c-1.73-4.39-6-7.5-11-7.5zM12 17c-2.76 0-5-2.24-5-5s2.24-5 5-5 5 2.24 5 5-2.24 5-5 5zm0-8c-1.66 0-3 1.34-3 3s1.34 3 3 3 3-1.34 3-3-1.34-3-3-3z"/></svg>"##
            }
            Self::Hidden => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#fff" opacity="0.45" d="M12 4.5C7 4.5 2.73 7.61 1 12c1.73 4.39 6 7.5 11 7.5s9.27-3.11 11-7.5c-1.73-4.39-6-7.5-11-7.5zM12 17c-2.76 0-5-2.24-5-5s2.24-5 5-5 5 2.24 5 5-2.24 5-5 5zm0-8c-1.66 0-3 1.34-3 3s1.34 3 3 3 3-1.34 3-3-1.34-3-3-3z"/><line x1="2" y1="2" x2="22" y2="22" stroke="#fff" stroke-width="2"/></svg>"##
            }
            Self::People => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M16 11c1.66 0 2.99-1.34 2.99-3S17.66 5 16 5c-1.66 0-3 1.34-3 3s1.34 3 3 3zm-8 0c1.66 0 2.99-1.34 2.99-3S9.66 5 8 5C6.34 5 5 6.34 5 8s1.34 3 3 3zm0 2c-2.33 0-7 1.17-7 3.5V19h14v-2.5c0-2.33-4.67-3.5-7-3.5zm8 0c-.29 0-.62.02-.97.05 1.16.84 1.97 1.97 1.97 3.45V19h6v-2.5c0-2.33-4.67-3.5-7-3.5z"/></svg>"##
            }
            Self::Mic => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M12 14a3 3 0 0 0 3-3V5a3 3 0 0 0-6 0v6a3 3 0 0 0 3 3zm5-3a5 5 0 0 1-10 0H5a7 7 0 0 0 6 6.92V21h2v-3.08A7 7 0 0 0 19 11h-2z"/></svg>"##
            }
            Self::MicOff => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M15 11V5a3 3 0 0 0-5.94-.6L15 10.34V11zm4 0h-2c0 .74-.16 1.44-.45 2.07l1.48 1.48A6.96 6.96 0 0 0 19 11zM4.27 3 3 4.27l6 6V11a3 3 0 0 0 4.18 2.76l1.53 1.53A5 5 0 0 1 7 11H5a7 7 0 0 0 6 6.92V21h2v-3.08a6.9 6.9 0 0 0 2.97-1.06L19.73 21 21 19.73 4.27 3z"/></svg>"##
            }
            Self::Headset => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M12 3a9 9 0 0 0-9 9v7a2 2 0 0 0 2 2h3v-8H5v-1a7 7 0 0 1 14 0v1h-3v8h3a2 2 0 0 0 2-2v-7a9 9 0 0 0-9-9z"/></svg>"##
            }
            Self::HeadsetOff => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M12 5a7 7 0 0 1 7 7v1h-1.17l2.98 2.98V12a9 9 0 0 0-14.37-7.24l1.44 1.44A6.97 6.97 0 0 1 12 5zM3.27 2 2 3.27l2.24 2.24A8.96 8.96 0 0 0 3 12v7a2 2 0 0 0 2 2h3v-8H5v-1c0-1.2.3-2.33.83-3.32L16 18.85V21h2.15l2.58 2.58L22 22.31 3.27 2z"/></svg>"##
            }
            Self::Hangup => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M12 9c-1.6 0-3.15.25-4.6.72v3.1c0 .39-.23.74-.56.9-.98.49-1.87 1.12-2.66 1.85a1 1 0 0 1-1.41-.02L.29 13.08a1 1 0 0 1 0-1.41C3.34 8.78 7.46 7 12 7s8.66 1.78 11.71 4.67a1 1 0 0 1 0 1.41l-2.48 2.47a1 1 0 0 1-1.41.02 11.27 11.27 0 0 0-2.67-1.85 1 1 0 0 1-.56-.9v-3.1A15.09 15.09 0 0 0 12 9z"/></svg>"##
            }
            Self::Chevron => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M7 14.5l5-5 5 5z"/></svg>"##
            }
            Self::Plus => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z"/></svg>"##
            }
            Self::Wave => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M3 10h2v4H3zm4-3h2v10H7zm4-4h2v18h-2zm4 4h2v10h-2zm4 3h2v4h-2z"/></svg>"##
            }
            Self::Power => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M11 3h2v10h-2zm5.56 2.44-1.45 1.45A5.97 5.97 0 0 1 18 12a6 6 0 0 1-12 0c0-2.17 1.16-4.06 2.88-5.12L7.44 5.44A7.96 7.96 0 0 0 4 12a8 8 0 0 0 16 0c0-2.72-1.36-5.12-3.44-6.56z"/></svg>"##
            }
            Self::Trash => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M6 19a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V7H6v12zM19 4h-3.5l-1-1h-5l-1 1H5v2h14V4z"/></svg>"##
            }
            Self::VoiceRoom => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M3 9v6h4l5 5V4L7 9H3zm13.5 3A4.5 4.5 0 0 0 14 8v8a4.47 4.47 0 0 0 2.5-4z"/></svg>"##
            }
            Self::Check => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M9 16.2 4.8 12l-1.4 1.4L9 19 21 7l-1.4-1.4z"/></svg>"##
            }
            Self::Dropdown => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M7 9.5l5 5 5-5z"/></svg>"##
            }
            Self::Download => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M11 4h2v8.17l3.59-3.58L18 10l-6 6-6-6 1.41-1.41L11 12.17zM5 18h14v2H5z"/></svg>"##
            }
            Self::PictureInPicture => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M19 11h-8v6h8v-6zm4 8V4.98C23 3.88 22.1 3 21 3H3c-1.1 0-2 .88-2 1.98V19c0 1.1.9 2 2 2h18c1.1 0 2-.9 2-2zm-2 .02H3V4.97h18v14.05z"/></svg>"##
            }
            Self::Compress => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff"><path d="M8 19h3v3h2v-3h3l-4-4-4 4zm8-15h-3V1h-2v3H8l4 4 4-4zM4 9v2h16V9H4zm0 3h16v2H4z"/></svg>"##
            }
        }
    }
}

impl Icon {
    /// For painting it some other way (turned, say).
    pub fn source(self) -> egui::ImageSource<'static> {
        egui::ImageSource::Bytes {
            uri: self.uri().into(),
            bytes: self.svg().as_bytes().into(),
        }
    }
}

/// Paints `icon` filling `rect`, in `color`.
pub fn paint_icon(ui: &Ui, icon: Icon, rect: Rect, color: Color32) {
    Image::from_bytes(icon.uri(), icon.svg().as_bytes())
        .tint(color)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

/// `AVATAR_COLORS` and `colorFor` (dom.ts): the same seed gets the same color everywhere.
const AVATAR_COLORS: [Color32; 5] = [
    Color32::from_rgb(0x58, 0x65, 0xf2),
    Color32::from_rgb(0x3b, 0xa5, 0x5c),
    Color32::from_rgb(0xfa, 0xa6, 0x1a),
    Color32::from_rgb(0xeb, 0x45, 0x9f),
    Color32::from_rgb(0x74, 0x7f, 0x8d),
];

pub fn color_for(seed: &str) -> Color32 {
    let hash = seed.encode_utf16().fold(0u32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(u32::from(unit))
    });
    AVATAR_COLORS[hash as usize % AVATAR_COLORS.len()]
}

/// Two letters from a name (dom.ts's `initials`).
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let letters: String = match words.as_slice() {
        [] => "?".to_owned(),
        [only] => only.chars().take(2).collect(),
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    };
    letters.to_uppercase()
}

/// A round avatar: the Discord picture when there is one, colored initials otherwise --
/// also when the picture won't load (an address saved before the person changed their
/// picture on Discord no longer exists), where egui would draw its red warning sign.
pub fn paint_avatar(ui: &Ui, rect: Rect, name: &str, url: Option<&str>, seed: &str) {
    let radius = CornerRadius::same((rect.width() / 2.0).round() as u8);
    if let Some(url) = url {
        let image = Image::from_uri(url.to_owned())
            .corner_radius(radius)
            .fit_to_exact_size(rect.size());
        if image.load_for_size(ui.ctx(), rect.size()).is_ok() {
            image.paint_at(ui, rect);
            return;
        }
    }
    ui.painter().rect_filled(rect, radius, color_for(seed));
    let letter: String = initials(name).chars().take(1).collect();
    let size = (rect.width() * 0.45).round();
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        theme::font(size, Weight::Bold),
        Color32::WHITE,
    );
}

/// `.desk-live`: the small red "AO VIVO" badge. Returns its width.
pub fn paint_live_badge(ui: &Ui, right_center: Pos2, font_size: f32, padding: Vec2) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        "AO VIVO".to_owned(),
        theme::font(font_size, Weight::Bold),
        Color32::WHITE,
    );
    let size = galley.size() + padding * 2.0;
    let rect = Rect::from_min_size(
        pos2(right_center.x - size.x, right_center.y - size.y / 2.0),
        size,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), theme::RED);
    ui.painter()
        .galley(rect.min + padding, galley, Color32::WHITE);
    size.x
}

/// Text laid out on one line, cut with "…" when it is wider than `max_width`.
pub fn paint_text(
    ui: &Ui,
    pos: Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(1.0));
    let galley = ui.painter().layout_job(job);
    let rect = anchor.anchor_size(pos, galley.size());
    ui.painter().galley(rect.min, galley, color);
    rect
}

/// Wrapped, centred paragraph; returns its height.
pub fn paint_paragraph(
    ui: &Ui,
    top_center: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
    line_height: f32,
) -> f32 {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job.wrap.max_width = width;
    job.halign = egui::Align::Center;
    let galley = ui.painter().layout_job(job);
    let height = galley.size().y;
    ui.painter().galley(top_center, galley, color);
    height
}

/// A thin line under a 48px header (`box-shadow: 0 1px 0 rgba(0,0,0,.25)`).
pub fn paint_header_shadow(ui: &Ui, rect: Rect) {
    let y = rect.bottom() + 0.5;
    ui.painter().line_segment(
        [pos2(rect.left(), y), pos2(rect.right(), y)],
        Stroke::new(1.0, Color32::from_black_alpha(64)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_match_the_web_app() {
        assert_eq!(initials("ana maria"), "AM");
        assert_eq!(initials("bob"), "BO");
        assert_eq!(initials("   "), "?");
    }

    #[test]
    fn avatar_color_matches_dom_ts() {
        // "a" = 97 -> 97 % 5 = 2; "ab" = 97*31+98 = 3105 -> 0.
        assert_eq!(color_for("a"), AVATAR_COLORS[2]);
        assert_eq!(color_for("ab"), AVATAR_COLORS[0]);
    }
}
