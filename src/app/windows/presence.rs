//! Whether an account's worker hears that someone is looking at it. Pure.
//!
//! The main window tells each account's worker whether the person is in
//! front of it, and only when that changes: for the account it shows, as
//! its own window has the keyboard. An extra window with the keyboard shows
//! its account too. What the main window last told is kept apart from what
//! the worker last heard, so the main window does not tell the opposite of
//! a window in every frame.

/// What was told about one account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// What the main window told last, as it records it.
    main: Option<bool>,
    /// What the worker heard last, from either.
    worker: Option<bool>,
}

/// What to tell the worker now, if anything. `main` is what the main window
/// records having told it; `window`, whether an extra window showing the
/// account has the person in front of it. Nothing before the main window
/// has told anything.
pub fn tell(told: &mut Told, main: Option<bool>, window: bool) -> Option<bool> {
    if told.main != main {
        // The main window has just told it so itself.
        told.main = main;
        told.worker = main;
    }
    let online = main? || window;
    if told.worker == Some(online) {
        return None;
    }
    told.worker = Some(online);
    Some(online)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_window_tells_alone_while_no_window_looks() {
        let mut told = Told::default();
        assert_eq!(tell(&mut told, None, true), None);
        assert_eq!(tell(&mut told, Some(true), false), None);
        assert_eq!(tell(&mut told, Some(false), false), None);
    }

    #[test]
    fn a_window_with_the_keyboard_keeps_its_account_online() {
        let mut told = Told::default();
        // The main window lost the keyboard to the window and told offline.
        assert_eq!(tell(&mut told, Some(false), true), Some(true));
        // Nothing changes from frame to frame.
        assert_eq!(tell(&mut told, Some(false), true), None);
        assert_eq!(tell(&mut told, Some(false), true), None);
        // The window lost the keyboard too.
        assert_eq!(tell(&mut told, Some(false), false), Some(false));
        assert_eq!(tell(&mut told, Some(false), false), None);
    }

    #[test]
    fn what_the_main_window_tells_since_counts_as_heard() {
        let mut told = Told::default();
        assert_eq!(tell(&mut told, Some(false), true), Some(true));
        // The main window took the keyboard back and told online itself.
        assert_eq!(tell(&mut told, Some(true), false), None);
        // And lost it to nobody.
        assert_eq!(tell(&mut told, Some(false), false), None);
    }
}
