//! The viewer's side: egui events over the video turned into remote input, with x and y
//! taken over the picture itself (letterbox bars excluded).

use std::time::{Duration, Instant};

use eframe::egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect};

use super::event::{MAX_TEXT, MAX_WHEEL, MouseButton, RemoteInputEvent};
use super::keys::vk_for;

/// 60 moves a second at most; clicks, keys and text go at once.
const MOVE_EVERY: Duration = Duration::from_micros(16_667);
/// egui wheel "points" per line, for trackpads and smooth wheels.
const POINTS_PER_LINE: f32 = 40.0;

/// (x, y) over `image`, 0..=1; None outside the picture.
pub fn normalize(image: Rect, pos: Pos2) -> Option<(f32, f32)> {
    if !image.contains(pos) || image.width() <= 0.0 || image.height() <= 0.0 {
        return None;
    }
    Some(((pos.x - image.left()) / image.width(), (pos.y - image.top()) / image.height()))
}

fn clamped(image: Rect, pos: Pos2) -> (f32, f32) {
    normalize(image, image.clamp(pos)).unwrap_or((0.0, 0.0))
}

fn button(button: PointerButton) -> Option<MouseButton> {
    match button {
        PointerButton::Primary => Some(MouseButton::Left),
        PointerButton::Secondary => Some(MouseButton::Right),
        PointerButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

/// Keys whose press types nothing: sent as keys. The rest arrive as Event::Text.
fn types_nothing(key: Key) -> bool {
    let name = key.name();
    vk_for(name).is_some() && name != "Space" && name.chars().count() > 1
}

fn tap(key: &str) -> Vec<RemoteInputEvent> {
    [true, false].map(|down| RemoteInputEvent::Key { key: key.into(), down }).into()
}

/// Text in pieces the protocol takes (MAX_TEXT UTF-16 units each).
fn text_pieces(text: &str) -> Vec<RemoteInputEvent> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    for c in text.chars() {
        if piece.encode_utf16().count() + c.len_utf16() > MAX_TEXT {
            pieces.push(RemoteInputEvent::Text(std::mem::take(&mut piece)));
        }
        piece.push(c);
    }
    if !piece.is_empty() {
        pieces.push(RemoteInputEvent::Text(piece));
    }
    pieces
}

fn wheel_lines(unit: MouseWheelUnit, delta: f32) -> f32 {
    let lines = match unit {
        MouseWheelUnit::Point => delta / POINTS_PER_LINE,
        MouseWheelUnit::Line => delta,
        MouseWheelUnit::Page => delta * 3.0,
    };
    lines.clamp(-MAX_WHEEL, MAX_WHEEL)
}

/// What one egui event means for the remote PC. Pointer events need the pointer over the
/// picture (a release always goes, so nothing stays pressed); keyboard ones need focus.
pub fn translate(event: &Event, image: Rect, keyboard_focus: bool) -> Vec<RemoteInputEvent> {
    match event {
        Event::PointerMoved(pos) => normalize(image, *pos)
            .map(|(x, y)| RemoteInputEvent::Move { x, y })
            .into_iter()
            .collect(),
        Event::PointerButton { pos, button: pressed_button, pressed, .. } => {
            let Some(button) = button(*pressed_button) else { return Vec::new() };
            let at = if *pressed { normalize(image, *pos) } else { Some(clamped(image, *pos)) };
            at.map(|(x, y)| RemoteInputEvent::Button { button, down: *pressed, x, y })
                .into_iter()
                .collect()
        }
        Event::MouseWheel { unit, delta, .. } => {
            // egui's x grows to the left, Windows' horizontal wheel to the right.
            let (dx, dy) = (-wheel_lines(*unit, delta.x), wheel_lines(*unit, delta.y));
            if dx == 0.0 && dy == 0.0 { Vec::new() } else { vec![RemoteInputEvent::Wheel { dx, dy }] }
        }
        _ if !keyboard_focus => Vec::new(),
        Event::Text(text) => text_pieces(text),
        Event::Key { key, pressed, modifiers, .. } => {
            let with_shortcut = modifiers.ctrl || modifiers.alt || modifiers.command;
            // A release always goes, so a key let go after Ctrl doesn't stay held.
            let sent = types_nothing(*key) || with_shortcut || !*pressed;
            if sent && vk_for(key.name()).is_some() {
                vec![RemoteInputEvent::Key { key: key.name().into(), down: *pressed }]
            } else {
                Vec::new()
            }
        }
        // egui turns these shortcuts into events of their own.
        Event::Copy => tap("C"),
        Event::Cut => tap("X"),
        Event::Paste(_) => tap("V"),
        Event::ModifiersChanged(modifiers) => vec![modifiers_event(*modifiers)],
        _ => Vec::new(),
    }
}

pub fn modifiers_event(modifiers: Modifiers) -> RemoteInputEvent {
    RemoteInputEvent::Modifiers { ctrl: modifiers.ctrl, shift: modifiers.shift, alt: modifiers.alt }
}

/// Holds back moves past 60 a second, keeping only the latest for `flush`.
#[derive(Default)]
pub struct MoveThrottle {
    last_sent: Option<Instant>,
    waiting: Option<RemoteInputEvent>,
}

impl MoveThrottle {
    pub fn offer(&mut self, event: RemoteInputEvent, now: Instant) -> Option<RemoteInputEvent> {
        if self.last_sent.is_some_and(|sent| now.duration_since(sent) < MOVE_EVERY) {
            self.waiting = Some(event);
            return None;
        }
        self.last_sent = Some(now);
        self.waiting = None;
        Some(event)
    }

    pub fn flush(&mut self, now: Instant) -> Option<RemoteInputEvent> {
        if self.last_sent.is_some_and(|sent| now.duration_since(sent) < MOVE_EVERY) {
            return None;
        }
        let event = self.waiting.take()?;
        self.last_sent = Some(now);
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Rect, pos2};
    use std::time::{Duration, Instant};

    fn image() -> Rect {
        Rect::from_min_max(pos2(100.0, 50.0), pos2(300.0, 150.0))
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn normalizes_over_the_picture_only() {
        assert_eq!(normalize(image(), pos2(200.0, 100.0)), Some((0.5, 0.5)));
        assert_eq!(normalize(image(), pos2(100.0, 150.0)), Some((0.0, 1.0)));
        assert_eq!(normalize(image(), pos2(50.0, 100.0)), None);
    }

    #[test]
    fn types_text_only_with_keyboard_focus() {
        assert_eq!(translate(&Event::Text("ç".into()), image(), true), vec![RemoteInputEvent::Text("ç".into())]);
        assert_eq!(translate(&Event::Text("ç".into()), image(), false), vec![]);
    }

    #[test]
    fn sends_keys_that_dont_type_text_or_come_with_ctrl() {
        assert_eq!(translate(&key(Key::A, Modifiers::NONE), image(), true), vec![]);
        assert_eq!(
            translate(&key(Key::A, Modifiers::CTRL), image(), true),
            vec![RemoteInputEvent::Key { key: "A".into(), down: true }]
        );
        assert_eq!(
            translate(&key(Key::Escape, Modifiers::NONE), image(), true),
            vec![RemoteInputEvent::Key { key: "Escape".into(), down: true }]
        );
        assert_eq!(
            translate(&Event::Copy, image(), true),
            vec![
                RemoteInputEvent::Key { key: "C".into(), down: true },
                RemoteInputEvent::Key { key: "C".into(), down: false },
            ]
        );
    }

    #[test]
    fn clicks_inside_the_picture_and_always_lets_go() {
        let press = Event::PointerButton { pos: pos2(200.0, 100.0), button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        assert_eq!(
            translate(&press, image(), false),
            vec![RemoteInputEvent::Button { button: MouseButton::Left, down: true, x: 0.5, y: 0.5 }]
        );
        let outside = Event::PointerButton { pos: pos2(10.0, 10.0), button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        assert_eq!(translate(&outside, image(), false), vec![]);
        let release = Event::PointerButton { pos: pos2(10.0, 10.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE };
        assert_eq!(
            translate(&release, image(), false),
            vec![RemoteInputEvent::Button { button: MouseButton::Left, down: false, x: 0.0, y: 0.0 }]
        );
    }

    #[test]
    fn sends_at_most_60_moves_a_second_and_keeps_the_last() {
        let start = Instant::now();
        let mut throttle = MoveThrottle::default();
        let at = |x: f32| RemoteInputEvent::Move { x, y: 0.5 };
        assert_eq!(throttle.offer(at(0.1), start), Some(at(0.1)));
        assert_eq!(throttle.offer(at(0.2), start + Duration::from_millis(5)), None);
        assert_eq!(throttle.offer(at(0.3), start + Duration::from_millis(10)), None);
        assert_eq!(throttle.flush(start + Duration::from_millis(12)), None);
        assert_eq!(throttle.flush(start + Duration::from_millis(17)), Some(at(0.3)));
        assert_eq!(throttle.flush(start + Duration::from_millis(40)), None);
    }

    #[test]
    fn always_forwards_a_key_release_so_nothing_stays_held() {
        let release = Event::Key { key: Key::A, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        assert_eq!(
            translate(&release, image(), true),
            vec![RemoteInputEvent::Key { key: "A".into(), down: false }]
        );
    }
}
