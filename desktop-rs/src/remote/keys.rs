//! The keys a controller may press, by egui name, as Windows virtual-key codes. A
//! closed table: anything else (the Windows key, media keys…) is dropped.

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;

pub fn vk_for(name: &str) -> Option<u16> {
    let named = match name {
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Enter" => 0x0D,
        "Escape" => 0x1B,
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "Left" => 0x25,
        "Up" => 0x26,
        "Right" => 0x27,
        "Down" => 0x28,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        _ => 0,
    };
    if named != 0 {
        return Some(named);
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c @ ('0'..='9' | 'A'..='Z')), None) => Some(c as u16),
        (Some('F'), Some(_)) => match name[1..].parse::<u16>() {
            Ok(n @ 1..=12) => Some(0x70 + n - 1),
            _ => None,
        },
        _ => None,
    }
}

/// Keys SendInput must flag KEYEVENTF_EXTENDEDKEY, or they arrive as the numpad's.
pub fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_keys_that_dont_type_text() {
        assert_eq!(vk_for("Enter"), Some(0x0D));
        assert_eq!(vk_for("Escape"), Some(0x1B));
        assert_eq!(vk_for("A"), Some(0x41));
        assert_eq!(vk_for("7"), Some(0x37));
        assert_eq!(vk_for("F12"), Some(0x7B));
        assert_eq!(vk_for("Left"), Some(0x25));
        assert_eq!(vk_for("LWin"), None);
        assert_eq!(vk_for("F13"), None);
        assert_eq!(vk_for(""), None);
    }

    #[test]
    fn marks_the_extended_keys() {
        assert!(is_extended(0x25));
        assert!(is_extended(0x2E));
        assert!(!is_extended(0x0D));
        assert!(!is_extended(0x41));
    }
}
