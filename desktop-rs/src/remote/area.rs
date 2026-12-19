//! Where the viewer's 0..1 coordinates land on this PC's screen.

/// A rectangle in virtual-desktop pixels; right and bottom are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn width(self) -> i32 {
        self.right - self.left
    }

    fn height(self) -> i32 {
        self.bottom - self.top
    }
}

/// The pixel at (x, y) of `rect`, both 0..=1; None outside that or for an empty rect.
pub fn to_screen(rect: ScreenRect, x: f32, y: f32) -> Option<(i32, i32)> {
    let unit = |value: f32| value.is_finite() && (0.0..=1.0).contains(&value);
    if !unit(x) || !unit(y) || rect.width() <= 0 || rect.height() <= 0 {
        return None;
    }
    let along = |start: i32, length: i32, fraction: f32| {
        start + ((fraction * length as f32) as i32).min(length - 1)
    };
    Some((along(rect.left, rect.width(), x), along(rect.top, rect.height(), y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_onto_a_monitor_left_of_the_main_one() {
        let monitor = ScreenRect { left: -1920, top: 0, right: 0, bottom: 1080 };
        assert_eq!(to_screen(monitor, 0.5, 0.5), Some((-960, 540)));
        assert_eq!(to_screen(monitor, 0.0, 0.0), Some((-1920, 0)));
        assert_eq!(to_screen(monitor, 1.0, 1.0), Some((-1, 1079)));
        assert_eq!(to_screen(monitor, 1.01, 0.5), None);
        assert_eq!(to_screen(monitor, 0.5, f32::NAN), None);
    }

    #[test]
    fn knows_when_a_point_is_inside() {
        let bar = ScreenRect { left: 100, top: 0, right: 500, bottom: 40 };
        assert!(bar.contains((100, 0)));
        assert!(bar.contains((499, 39)));
        assert!(!bar.contains((500, 10)));
        assert!(!bar.contains((300, 40)));
    }
}
