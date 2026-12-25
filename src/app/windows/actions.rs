//! Which of an extra window's actions the main window carries out instead.
//! Pure: it reads an action and says where it goes.
//!
//! An extra window is a second [`crate::app::App`] with one account lent to
//! it. What belongs to the whole app (its settings, its lock, quitting, the
//! list of accounts, a call) is the main window's: done in the extra window,
//! it would change a copy that nobody keeps, or nothing at all.

use crate::model::{Action, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The window carries it out itself.
    Here,
    /// The main window carries it out. `show` brings the main window
    /// forward, for what opens there.
    Main { show: bool },
    /// The main window carries it out for the window's account, not for the
    /// one the main window shows.
    MainForAccount { show: bool },
    /// Nothing carries it out: it has no meaning in a window that holds one
    /// account.
    Drop,
}

pub fn route(action: &Action) -> Route {
    match action {
        // The settings, the themes and the updates are the app's.
        Action::ToggleSettings
        | Action::Open(Page::Settings | Page::Wallpaper)
        | Action::ShowUpdate
        | Action::DownloadUpdate
        | Action::InstallUpdate
        | Action::AppLockForm(_)
        | Action::SubmitAppLockForm
        | Action::SetAutoLock(_) => Route::Main { show: true },
        Action::SetTheme(_)
        | Action::SetFont(_)
        | Action::SetCustomTitlebar(_)
        | Action::SetInterfaceLanguage(_)
        | Action::SetCustomTheme(_)
        | Action::SetWallpaperColor(_)
        | Action::SetWallpaperDoodles(_)
        | Action::PickWallpaperImage
        | Action::RemoveWallpaperImage
        | Action::ReloadThemes
        | Action::OpenThemesFolder
        | Action::SettingsChanged
        | Action::SetStartWithSystem(_)
        | Action::SetNotificationSound { .. }
        | Action::PickNotificationSound { .. }
        | Action::PickDownloadFolder
        | Action::SetDownloadFolder(_)
        | Action::SetKeepChatsArchived(_)
        | Action::SetProxy(_)
        | Action::SetPreferredDevice(..)
        | Action::ZoomBy(_)
        | Action::ResetZoom
        | Action::CloseUpdate
        | Action::LockApp
        | Action::Quit => Route::Main { show: false },
        // The accounts: adding one, or removing one by name.
        Action::AddAccount | Action::RemoveAccount(_) | Action::ClearMediaCache(_) => {
            Route::Main { show: true }
        }
        Action::SetAccountNotifications(..) => Route::Main { show: false },
        // Unlinking names no account: it means the one on screen.
        Action::Unlink => Route::MainForAccount { show: true },
        // A call runs in the main window, which hears its events.
        Action::StartCall(_)
        | Action::StartVideoCall(_)
        | Action::CallWithoutProxy { .. }
        | Action::JoinCallLink { .. } => Route::MainForAccount { show: true },
        Action::AnswerCall
        | Action::AnswerCallWithoutProxy(..)
        | Action::DeclineCall
        | Action::HangupCall
        | Action::ReturnToCall => Route::Main { show: true },
        Action::SetCallMuted(_)
        | Action::SetCallSpeakerMuted(_)
        | Action::SetCallCamera(_)
        | Action::SetCallMicrophone(_)
        | Action::SetCallSpeaker(_)
        | Action::SetCallCameraDevice(_)
        | Action::LeaveCallSurface
        | Action::ToggleCallFullscreen => Route::Main { show: false },
        // One account, so nothing to switch to or to cancel adding.
        Action::SwitchAccount(_) | Action::CycleAccount(_) | Action::CancelAddAccount => {
            Route::Drop
        }
        _ => Route::Here,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AccountId;

    #[test]
    fn the_app_wide_go_to_the_main_window() {
        assert_eq!(route(&Action::Quit), Route::Main { show: false });
        assert_eq!(route(&Action::LockApp), Route::Main { show: false });
        assert_eq!(route(&Action::ZoomBy(0.1)), Route::Main { show: false });
        assert_eq!(route(&Action::ToggleSettings), Route::Main { show: true });
        assert_eq!(
            route(&Action::Open(Page::Settings)),
            Route::Main { show: true }
        );
        assert_eq!(route(&Action::AddAccount), Route::Main { show: true });
        assert_eq!(
            route(&Action::RemoveAccount(AccountId("2".into()))),
            Route::Main { show: true }
        );
    }

    #[test]
    fn what_names_no_account_goes_for_the_window_s_own() {
        assert_eq!(route(&Action::Unlink), Route::MainForAccount { show: true });
        assert_eq!(
            route(&Action::StartCall("ada".into())),
            Route::MainForAccount { show: true }
        );
    }

    #[test]
    fn the_chats_stay_in_the_window() {
        assert_eq!(route(&Action::Open(Page::Chats)), Route::Here);
        assert_eq!(route(&Action::OpenChat("ada".into())), Route::Here);
        assert_eq!(route(&Action::CloseWindow), Route::Here);
    }

    #[test]
    fn switching_accounts_means_nothing_in_a_window_of_one() {
        assert_eq!(
            route(&Action::SwitchAccount(AccountId("2".into()))),
            Route::Drop
        );
        assert_eq!(route(&Action::CycleAccount(1)), Route::Drop);
    }
}
