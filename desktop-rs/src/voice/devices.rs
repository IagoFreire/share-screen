//! Microphones and outputs (voiceDevices.ts). Like Chromium's list, the first entry is
//! "Padrão", which follows whatever Windows uses; the others are fixed devices.

use cpal::traits::{DeviceTrait, HostTrait};

pub const DEFAULT_ID: &str = "default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Input,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub label: String,
}

/// The saved device when it's still there, else "Padrão", else the first.
pub fn choose(devices: &[AudioDevice], saved: Option<&str>) -> Option<String> {
    let has = |id: &str| devices.iter().any(|device| device.id == id);
    saved
        .filter(|id| has(id))
        .or_else(|| Some(DEFAULT_ID).filter(|id| has(id)))
        .map(str::to_owned)
        .or_else(|| devices.first().map(|device| device.id.clone()))
}

/// Drops the USB id some devices carry in their name: "Mic (046d:0825)" → "Mic".
pub fn clean_label(label: &str) -> String {
    let trimmed = label.trim_end();
    if let Some(open) = trimmed.rfind(" (")
        && let Some(inner) = trimmed[open + 2..].strip_suffix(')')
        && is_usb_id(inner)
    {
        return trimmed[..open].trim().to_owned();
    }
    trimmed.trim().to_owned()
}

fn is_usb_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 9
        && bytes[4] == b':'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || byte.is_ascii_hexdigit())
}

fn label_of(device: &cpal::Device, fallback: &str, index: usize) -> String {
    let name = device
        .description()
        .map(|description| clean_label(description.name()))
        .unwrap_or_default();
    if name.is_empty() {
        format!("{fallback} {}", index + 1)
    } else {
        name
    }
}

/// What the device panel lists.
pub fn list(kind: DeviceKind) -> Vec<AudioDevice> {
    let host = cpal::default_host();
    let (devices, default, fallback) = match kind {
        DeviceKind::Input => (
            host.input_devices().map(|all| all.collect::<Vec<_>>()),
            host.default_input_device(),
            "Microfone",
        ),
        DeviceKind::Output => (
            host.output_devices().map(|all| all.collect::<Vec<_>>()),
            host.default_output_device(),
            "Saída",
        ),
    };
    let devices = devices.unwrap_or_default();
    let mut listed = Vec::with_capacity(devices.len() + 1);
    if let Some(default) = default {
        listed.push(AudioDevice {
            id: DEFAULT_ID.to_owned(),
            label: format!("Padrão - {}", label_of(&default, fallback, 0)),
        });
    }
    for (index, device) in devices.iter().enumerate() {
        let Ok(id) = device.id() else {
            continue;
        };
        listed.push(AudioDevice {
            id: id.to_string(),
            label: label_of(device, fallback, index),
        });
    }
    listed
}

/// The device to open: the saved one while it's there, else Windows' default.
pub fn open(kind: DeviceKind, id: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let wanted = id.filter(|id| *id != DEFAULT_ID);
    if let Some(wanted) = wanted {
        let devices = match kind {
            DeviceKind::Input => host.input_devices().map(|all| all.collect::<Vec<_>>()),
            DeviceKind::Output => host.output_devices().map(|all| all.collect::<Vec<_>>()),
        };
        let found = devices
            .unwrap_or_default()
            .into_iter()
            .find(|device| device.id().is_ok_and(|id| id.to_string() == wanted));
        if found.is_some() {
            return found;
        }
    }
    match kind {
        DeviceKind::Input => host.default_input_device(),
        DeviceKind::Output => host.default_output_device(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            label: id.into(),
        }
    }

    #[test]
    fn picks_the_saved_device_then_the_default() {
        let devices = [device("default"), device("a"), device("b")];
        assert_eq!(choose(&devices, Some("b")).as_deref(), Some("b"));
        assert_eq!(choose(&devices, Some("gone")).as_deref(), Some("default"));
        assert_eq!(choose(&devices[1..], None).as_deref(), Some("a"));
        assert_eq!(choose(&[], None), None);
    }

    #[test]
    fn drops_usb_ids_from_names() {
        assert_eq!(clean_label("Webcam Mic (046d:0825) "), "Webcam Mic");
        assert_eq!(
            clean_label("Microfone (Realtek Audio)"),
            "Microfone (Realtek Audio)"
        );
    }

    #[test]
    #[ignore = "needs sound devices"]
    fn lists_this_pcs_devices() {
        for kind in [DeviceKind::Input, DeviceKind::Output] {
            let devices = list(kind);
            println!("{kind:?}: {devices:#?}");
            assert_eq!(
                devices.first().map(|device| device.id.as_str()),
                Some(DEFAULT_ID)
            );
        }
    }
}
