//! Which of an extra window's actions the main window carries out instead.
//! Pure: it reads an action and says where it goes.
//!
//! An extra window is a second [`crate::app::App`] with one account lent to
//! it. What belongs to the whole app (its settings, its lock, quitting, the
//! list of accounts, a call) is the main window's: done in the extra window,
//! it would change a copy that nobody keeps, or nothing at all.

use crate::model::{Action, Dialog, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The window carries it out itself.
    Here,
    /// The main window carries it out, whatever account it shows. `show`
    /// brings the main window forward, for what opens there.
    Main { show: bool },
    /// The main window turns to the window's account and carries it out
    /// there, brought forward: what it opens (the settings, a call, the
    /// question before one) is that account's, and is answered there.
    MainAs,
    /// Nothing carries it out: it has no meaning in a window that holds one
    /// account.
    Drop,
    /// Nothing carries it out, and the window says it is for the main window
    /// only: its answer does not say who asked, and could reach a window, or
    /// a chat, that did not ask for it.
    MainOnly,
}

pub fn route(action: &Action) -> Route {
    match action {
        // The settings are the app's, and the page shows the account on
        // screen.
        Action::ToggleSettings | Action::Open(Page::Settings | Page::Wallpaper) => Route::MainAs,
        Action::ShowUpdate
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
        | Action::CheckForUpdates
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
        // A call runs in the main window, which hears its events, and so
        // does the question asked before one.
        Action::StartCall(_)
        | Action::StartVideoCall(_)
        | Action::CallWithoutProxy { .. }
        | Action::JoinCallLink { .. } => Route::MainAs,
        Action::OpenUrl(url) if crate::safety::call_link(url).is_some() => Route::MainAs,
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
        // The answers come back without saying who asked: the picture opens
        // a sticker ready to send to the chat on screen, or goes into the
        // group being put together; the poll made, or the members added,
        // close the dialog that asked.
        Action::PickStickerPicture
        | Action::PickNewGroupPicture
        | Action::ShowDialog(Dialog::CreatePoll(_) | Dialog::AddGroupMembers(_))
        | Action::CreatePoll { .. }
        | Action::AddGroupMembers => Route::MainOnly,
        _ => Route::Here,
    }
}

/// The action as the main window carries it out for a window: asked for
/// from the window, the settings open, whatever the main window showed.
pub fn for_main(action: Action) -> Action {
    match action {
        Action::ToggleSettings => Action::Open(Page::Settings),
        action => action,
    }
}

/// The chat an action goes to a place in. The window showing that chat
/// carries it out, so the place is found where the chat is.
pub fn goes_into(action: &Action) -> Option<&str> {
    match action {
        Action::OpenMessage { chat, .. } => Some(chat),
        _ => None,
    }
}

/// The chat an action passed on to another window opens, or goes into: it
/// is carried out there only while that chat still exists.
pub fn chat_of(action: &Action) -> Option<&str> {
    match action {
        Action::OpenChat(chat) => Some(chat),
        action => goes_into(action),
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
        assert_eq!(route(&Action::CheckForUpdates), Route::Main { show: false });
        assert_eq!(route(&Action::AddAccount), Route::Main { show: true });
        assert_eq!(
            route(&Action::RemoveAccount(AccountId("2".into()))),
            Route::Main { show: true }
        );
    }

    #[test]
    fn the_settings_and_calls_open_for_the_window_s_account() {
        assert_eq!(route(&Action::ToggleSettings), Route::MainAs);
        assert_eq!(route(&Action::Open(Page::Settings)), Route::MainAs);
        assert_eq!(route(&Action::StartCall("ada".into())), Route::MainAs);
        assert_eq!(
            for_main(Action::ToggleSettings),
            Action::Open(Page::Settings)
        );
        assert_eq!(for_main(Action::Quit), Action::Quit);
    }

    #[test]
    fn a_call_link_asks_in_the_main_window_and_other_links_stay() {
        assert_eq!(
            route(&Action::OpenUrl(
                "https://call.whatsapp.com/voice/abcdefghijklmnopqrstuv".into()
            )),
            Route::MainAs
        );
        assert_eq!(
            route(&Action::OpenUrl("https://example.com/".into())),
            Route::Here
        );
    }

    #[test]
    fn the_chats_stay_in_the_window() {
        assert_eq!(route(&Action::Open(Page::Chats)), Route::Here);
        assert_eq!(route(&Action::OpenChat("ada".into())), Route::Here);
        assert_eq!(route(&Action::CloseWindow), Route::Here);
        assert_eq!(route(&Action::Unlink), Route::Here);
    }

    #[test]
    fn switching_accounts_means_nothing_in_a_window_of_one() {
        assert_eq!(
            route(&Action::SwitchAccount(AccountId("2".into()))),
            Route::Drop
        );
        assert_eq!(route(&Action::CycleAccount(1)), Route::Drop);
    }

    #[test]
    fn what_comes_back_without_its_asker_is_done_in_the_main_window_only() {
        assert_eq!(route(&Action::PickStickerPicture), Route::MainOnly);
        assert_eq!(route(&Action::PickNewGroupPicture), Route::MainOnly);
        assert_eq!(
            route(&Action::ShowDialog(Dialog::CreatePoll("ada".into()))),
            Route::MainOnly
        );
        assert_eq!(
            route(&Action::ShowDialog(Dialog::AddGroupMembers("g".into()))),
            Route::MainOnly
        );
        assert_eq!(route(&Action::AddGroupMembers), Route::MainOnly);
        // Other dialogs, and the rest of a new group, stay in the window.
        assert_eq!(route(&Action::ShowDialog(Dialog::NewChat)), Route::Here);
        assert_eq!(route(&Action::RemoveNewGroupPicture), Route::Here);
        assert_eq!(route(&Action::CreateGroup), Route::Here);
    }

    #[test]
    fn where_an_action_goes() {
        let open = Action::OpenMessage {
            chat: "ada".into(),
            message: "m".into(),
        };
        assert_eq!(goes_into(&open), Some("ada"));
        assert_eq!(goes_into(&Action::OpenChat("ada".into())), None);
        assert_eq!(chat_of(&open), Some("ada"));
        assert_eq!(chat_of(&Action::OpenChat("bob".into())), Some("bob"));
        assert_eq!(chat_of(&Action::Quit), None);
    }
}
