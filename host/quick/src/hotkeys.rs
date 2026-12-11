use global_hotkey::{hotkey::{Code, HotKey, Modifiers}, GlobalHotKeyEvent, HotKeyState};
use std::time::{Duration, Instant};

pub fn summon() -> HotKey { HotKey::new(Some(Modifiers::ALT), Code::Space) }
pub fn escape() -> HotKey { HotKey::new(None, Code::Escape) }

#[derive(Debug, PartialEq)]
pub enum Action { Summon, Hide, Ignore }

pub fn action(event: &GlobalHotKeyEvent, escape_enabled: bool) -> Action {
    if event.state != HotKeyState::Pressed { return Action::Ignore; }
    if event.id == summon().id() { Action::Summon }
    else if escape_enabled && event.id == escape().id() { Action::Hide }
    else { Action::Ignore }
}

#[derive(Default)]
pub struct EscapeScope {
    pub registered: bool,
    pub failed: bool,
    retry_after: Option<Instant>,
}

impl EscapeScope {
    pub fn sync(&mut self, visible: bool, mut change: impl FnMut(bool) -> Result<(), String>) -> Option<String> {
        if visible == self.registered {
            if !visible { self.failed = false; self.retry_after = None; }
            return None;
        }
        if self.retry_after.is_some_and(|at| at > Instant::now()) { return None; }
        match change(visible) {
            Ok(()) => { self.registered = visible; self.failed = false; self.retry_after = None; None }
            Err(error) => {
                self.retry_after = Some(Instant::now() + Duration::from_secs(1));
                let first_failure = !self.failed;
                self.failed = true;
                first_failure.then_some(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_never_summons_or_acts_outside_its_scope() {
        let event = |key: HotKey, state| GlobalHotKeyEvent { id: key.id(), state };
        assert_eq!(action(&event(summon(), HotKeyState::Pressed), false), Action::Summon);
        assert_eq!(action(&event(escape(), HotKeyState::Pressed), true), Action::Hide);
        assert_eq!(action(&event(escape(), HotKeyState::Pressed), false), Action::Ignore);
        assert_eq!(action(&event(escape(), HotKeyState::Released), true), Action::Ignore);
        assert_eq!(action(&event(HotKey::new(None, Code::KeyA), HotKeyState::Pressed), true), Action::Ignore);
    }

    #[test]
    fn registration_tracks_visibility_not_keyboard_focus() {
        let mut scope = EscapeScope::default();
        let mut changes = Vec::new();
        for visible in [false, true, true, false, false, true, false] {
            scope.sync(visible, |enabled| { changes.push(enabled); Ok(()) });
        }
        assert_eq!(changes, [true, false, true, false]);
        assert!(!scope.registered);
    }

    #[test]
    fn registration_failure_does_not_claim_success_or_change_capture_state() {
        let mut scope = EscapeScope::default();
        assert!(scope.sync(true, |_| Err("reserved by macOS".into())).is_some());
        assert!(!scope.registered);
        assert!(scope.failed);
        scope.sync(true, |_| panic!("failed registration must back off"));
        scope.sync(false, |_| panic!("nothing was registered"));
        assert!(!scope.failed);
        scope.sync(true, |_| Ok(()));
        assert!(scope.registered);
        scope.sync(false, |_| Ok(()));
        assert!(!scope.registered);
    }
}
