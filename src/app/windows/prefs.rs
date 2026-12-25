//! Which of the settings each window keeps for itself. Pure.
//!
//! The settings are the app's: an extra window runs with the main window's,
//! and what it changes in them (a code for the locked chats, the emoji used
//! last) goes back to the main window, which saves them. Where a window
//! sits and how wide its panes are stay its own, and what the main window
//! alone writes (the update check, the app lock, the themes it read) stays
//! the main window's.

use crate::settings::Settings;

/// The settings a window runs with: the main window's, with the window's
/// own place and panes, and no update check, which the main window alone
/// makes.
pub fn for_window(main: &Settings, window: &Settings) -> Settings {
    let mut settings = main.clone();
    keep_layout(&mut settings, window);
    settings.check_for_updates = false;
    settings
}

/// The main window's settings, with what a window changed in them.
pub fn for_main(main: &Settings, window: &Settings) -> Settings {
    let mut settings = window.clone();
    keep_layout(&mut settings, main);
    settings.check_for_updates = main.check_for_updates;
    settings.app_lock_hash = main.app_lock_hash.clone();
    settings.last_chat = main.last_chat.clone();
    settings.custom_theme_cache = main.custom_theme_cache.clone();
    settings.system_theme_cache = main.system_theme_cache.clone();
    settings.messages_theme = main.messages_theme;
    settings.theme_written = main.theme_written.clone();
    settings
}

fn keep_layout(settings: &mut Settings, from: &Settings) {
    settings.sidebar_width = from.sidebar_width;
    settings.search_pane_width = from.search_pane_width;
    settings.info_pane_width = from.info_pane_width;
    settings.window_width = from.window_width;
    settings.window_height = from.window_height;
    settings.window_x = from.window_x;
    settings.window_y = from.window_y;
    settings.window_maximized = from.window_maximized;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_runs_with_the_main_window_s_settings_and_its_own_panes() {
        let main = Settings {
            enter_sends: !Settings::default().enter_sends,
            check_for_updates: true,
            sidebar_width: 300.0,
            ..Settings::default()
        };
        let window = Settings {
            sidebar_width: 200.0,
            ..Settings::default()
        };
        let given = for_window(&main, &window);
        assert_eq!(given.enter_sends, main.enter_sends);
        assert!(!given.check_for_updates);
        assert_eq!(given.sidebar_width, 200.0);
    }

    #[test]
    fn what_a_window_changed_goes_back_without_its_panes_or_the_lock() {
        let main = Settings {
            check_for_updates: true,
            app_lock_hash: Some("hash".to_owned()),
            sidebar_width: 300.0,
            ..Settings::default()
        };
        let mut window = for_window(&main, &main);
        window.chat_lock_code_hash = Some("code".to_owned());
        window.sidebar_width = 200.0;
        window.app_lock_hash = None;
        let back = for_main(&main, &window);
        assert_eq!(back.chat_lock_code_hash.as_deref(), Some("code"));
        assert!(back.check_for_updates);
        assert_eq!(back.app_lock_hash.as_deref(), Some("hash"));
        assert_eq!(back.sidebar_width, 300.0);
    }

    #[test]
    fn a_window_that_changed_nothing_gives_back_the_same_settings() {
        let main = Settings {
            check_for_updates: true,
            ..Settings::default()
        };
        let window = for_window(&main, &main);
        assert_eq!(for_main(&main, &window), main);
    }
}
