//! What the presenter's app lets through, independent of the relay's own check: only
//! the allowed viewer, at a capped rate, never onto the control bar, and remembering what
//! is held down so ending control can let it all go.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::area::ScreenRect;
use super::event::{INPUT_PER_SECOND, MouseButton, RemoteInputEvent};
use super::keys::{VK_CONTROL, VK_MENU, VK_SHIFT, vk_for};

/// One thing to inject, already checked.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    MoveTo((i32, i32)),
    /// A press moves there first; a release goes wherever the pointer is.
    Button { button: MouseButton, down: bool },
    Wheel { dx: f32, dy: f32 },
    Key { vk: u16, down: bool },
    Text(String),
}

pub struct Gate {
    controller: Option<String>,
    blocked: Option<ScreenRect>,
    keys: BTreeSet<u16>,
    buttons: Vec<MouseButton>,
    window_start: Instant,
    count: u32,
}

impl Gate {
    pub fn new(now: Instant) -> Self {
        Self { controller: None, blocked: None, keys: BTreeSet::new(), buttons: Vec::new(), window_start: now, count: 0 }
    }

    pub fn activate(&mut self, user_id: &str) {
        self.controller = Some(user_id.to_owned());
    }

    /// Ends control; what to inject so nothing stays held down.
    pub fn deactivate(&mut self) -> Vec<Action> {
        self.controller = None;
        let buttons = self.buttons.drain(..).map(|button| Action::Button { button, down: false });
        let keys = std::mem::take(&mut self.keys).into_iter().map(|vk| Action::Key { vk, down: false });
        buttons.chain(keys).collect()
    }

    pub fn set_blocked(&mut self, rect: Option<ScreenRect>) {
        self.blocked = rect;
    }

    pub fn is_active(&self) -> bool {
        self.controller.is_some()
    }

    fn within_rate(&mut self, now: Instant) -> bool {
        if now.duration_since(self.window_start) >= Duration::from_secs(1) {
            self.window_start = now;
            self.count = 0;
        }
        self.count += 1;
        self.count <= INPUT_PER_SECOND
    }

    /// What to inject for `event` from `user_id`, or None to drop it. `point` is where a
    /// pointer event lands on screen, None when that is outside the shared area (or, for
    /// keys, when the shared window isn't the one in front).
    pub fn plan(&mut self, user_id: &str, event: &RemoteInputEvent, point: Option<(i32, i32)>, now: Instant) -> Option<Vec<Action>> {
        let release = matches!(
            event,
            RemoteInputEvent::Button { down: false, .. } | RemoteInputEvent::Key { down: false, .. }
        );
        // A release never counts against the cap, so nothing stays held after a burst.
        if self.controller.as_deref() != Some(user_id) || (!release && !self.within_rate(now)) {
            return None;
        }
        let allowed = |point: Option<(i32, i32)>, blocked: Option<ScreenRect>| {
            point.filter(|&p| !blocked.is_some_and(|rect| rect.contains(p)))
        };
        Some(match event {
            RemoteInputEvent::Move { .. } => vec![Action::MoveTo(point?)],
            RemoteInputEvent::Button { button, down: true, .. } => {
                let at = allowed(point, self.blocked)?;
                if !self.buttons.contains(button) {
                    self.buttons.push(*button);
                }
                vec![Action::MoveTo(at), Action::Button { button: *button, down: true }]
            }
            RemoteInputEvent::Button { button, down: false, .. } => {
                let held = self.buttons.iter().position(|b| b == button)?;
                self.buttons.remove(held);
                vec![Action::Button { button: *button, down: false }]
            }
            RemoteInputEvent::Wheel { dx, dy } => {
                point?;
                vec![Action::Wheel { dx: *dx, dy: *dy }]
            }
            RemoteInputEvent::Key { key, down } => {
                let vk = vk_for(key)?;
                if *down {
                    self.keys.insert(vk);
                } else if !self.keys.remove(&vk) {
                    return None;
                }
                vec![Action::Key { vk, down: *down }]
            }
            RemoteInputEvent::Text(text) => vec![Action::Text(text.clone())],
            RemoteInputEvent::Modifiers { ctrl, shift, alt } => {
                let changed: Vec<(u16, bool)> = [(VK_CONTROL, *ctrl), (VK_SHIFT, *shift), (VK_MENU, *alt)]
                    .into_iter()
                    .filter(|&(vk, down)| self.keys.contains(&vk) != down)
                    .collect();
                for &(vk, down) in &changed {
                    if down {
                        self.keys.insert(vk);
                    } else {
                        self.keys.remove(&vk);
                    }
                }
                changed.into_iter().map(|(vk, down)| Action::Key { vk, down }).collect()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::event::MouseButton;
    use crate::remote::keys::VK_CONTROL;
    use std::time::{Duration, Instant};

    fn active(now: Instant) -> Gate {
        let mut gate = Gate::new(now);
        gate.activate("7");
        gate
    }

    #[test]
    fn lets_nothing_through_before_control_is_given_or_from_someone_else() {
        let now = Instant::now();
        let mut gate = Gate::new(now);
        let key = RemoteInputEvent::Key { key: "A".into(), down: true };
        assert_eq!(gate.plan("7", &key, None, now), None);
        gate.activate("7");
        assert_eq!(gate.plan("8", &key, None, now), None);
        assert_eq!(gate.plan("7", &key, None, now), Some(vec![Action::Key { vk: 0x41, down: true }]));
        gate.deactivate();
        assert_eq!(gate.plan("7", &key, None, now), None);
    }

    #[test]
    fn lets_go_of_everything_held_when_control_ends() {
        let now = Instant::now();
        let mut gate = active(now);
        let press = RemoteInputEvent::Button { button: MouseButton::Left, down: true, x: 0.5, y: 0.5 };
        assert!(gate.plan("7", &press, Some((10, 10)), now).is_some());
        assert!(gate.plan("7", &RemoteInputEvent::Key { key: "A".into(), down: true }, None, now).is_some());
        let modifiers = RemoteInputEvent::Modifiers { ctrl: true, shift: false, alt: false };
        assert_eq!(gate.plan("7", &modifiers, None, now), Some(vec![Action::Key { vk: VK_CONTROL, down: true }]));

        let mut released = gate.deactivate();
        released.sort_by_key(|action| format!("{action:?}"));
        assert_eq!(
            released,
            vec![
                Action::Button { button: MouseButton::Left, down: false },
                Action::Key { vk: VK_CONTROL, down: false },
                Action::Key { vk: 0x41, down: false },
            ]
        );
        assert_eq!(gate.deactivate(), vec![]);
    }

    #[test]
    fn a_release_always_gets_through_even_off_the_shared_area() {
        let now = Instant::now();
        let mut gate = active(now);
        let press = RemoteInputEvent::Button { button: MouseButton::Right, down: true, x: 0.5, y: 0.5 };
        gate.plan("7", &press, Some((10, 10)), now);
        let release = RemoteInputEvent::Button { button: MouseButton::Right, down: false, x: 0.5, y: 0.5 };
        assert_eq!(
            gate.plan("7", &release, None, now),
            Some(vec![Action::Button { button: MouseButton::Right, down: false }])
        );
        // A press with nowhere to land is dropped.
        assert_eq!(gate.plan("7", &press, None, now), None);
    }

    #[test]
    fn never_clicks_on_the_control_bar() {
        let now = Instant::now();
        let mut gate = active(now);
        gate.set_blocked(Some(ScreenRect { left: 0, top: 0, right: 100, bottom: 40 }));
        let press = RemoteInputEvent::Button { button: MouseButton::Left, down: true, x: 0.0, y: 0.0 };
        assert_eq!(gate.plan("7", &press, Some((50, 20)), now), None);
        assert_eq!(
            gate.plan("7", &RemoteInputEvent::Move { x: 0.0, y: 0.0 }, Some((50, 20)), now),
            Some(vec![Action::MoveTo((50, 20))])
        );
        assert!(gate.plan("7", &press, Some((50, 60)), now).is_some());
    }

    #[test]
    fn drops_unknown_keys_and_types_text() {
        let now = Instant::now();
        let mut gate = active(now);
        assert_eq!(gate.plan("7", &RemoteInputEvent::Key { key: "LWin".into(), down: true }, None, now), None);
        assert_eq!(
            gate.plan("7", &RemoteInputEvent::Text("ç".into()), None, now),
            Some(vec![Action::Text("ç".into())])
        );
    }

    #[test]
    fn caps_events_at_240_a_second() {
        let now = Instant::now();
        let mut gate = active(now);
        let wheel = RemoteInputEvent::Wheel { dx: 0.0, dy: 1.0 };
        for _ in 0..240 {
            assert!(gate.plan("7", &wheel, Some((1, 1)), now).is_some());
        }
        assert_eq!(gate.plan("7", &wheel, Some((1, 1)), now), None);
        assert!(gate.plan("7", &wheel, Some((1, 1)), now + Duration::from_secs(1)).is_some());
    }

    #[test]
    fn scrolls_only_with_the_pointer_inside_the_shared_area() {
        let now = Instant::now();
        let mut gate = active(now);
        let wheel = RemoteInputEvent::Wheel { dx: 0.0, dy: 1.0 };
        assert_eq!(gate.plan("7", &wheel, None, now), None);
        assert!(gate.plan("7", &wheel, Some((5, 5)), now).is_some());
    }

    #[test]
    fn a_release_gets_through_even_past_the_rate_cap() {
        let now = Instant::now();
        let mut gate = active(now);
        gate.plan("7", &RemoteInputEvent::Key { key: "A".into(), down: true }, None, now);
        let wheel = RemoteInputEvent::Wheel { dx: 0.0, dy: 1.0 };
        for _ in 0..300 {
            gate.plan("7", &wheel, Some((1, 1)), now);
        }
        assert_eq!(
            gate.plan("7", &RemoteInputEvent::Key { key: "A".into(), down: false }, None, now),
            Some(vec![Action::Key { vk: 0x41, down: false }])
        );
    }
}
