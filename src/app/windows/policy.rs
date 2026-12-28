//! What each window may do, decided from values alone: which window runs an
//! action, which one an answer belongs to, and when a chat's window opens or
//! goes away.

use crate::app::AttachmentId;
use crate::backend::Event;
use crate::model::{AccountId, Action, Dialog, InviteTarget, Page};

/// One of the app's windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowId {
    #[default]
    Main,
    /// A window that shows one chat, by its number.
    Chat(u64),
}

/// The chat `action` brings on screen, and its account when the action names
/// one.
pub fn opens(action: &Action) -> Option<(Option<&AccountId>, &str)> {
    match action {
        Action::OpenChat(chat)
        | Action::StartChat { id: chat, .. }
        | Action::OpenMessage { chat, .. }
        | Action::PrefillComposer { chat, .. } => Some((None, chat)),
        Action::OpenUnreadIn { account, chat } => Some((Some(account), chat)),
        _ => None,
    }
}

/// Whether `action` is about the chat or message the action before it brought
/// on screen, as a menu of the starred list pushes the two together.
pub fn follows(action: &Action) -> bool {
    matches!(
        action,
        Action::Reply(_) | Action::SelectMessage(_) | Action::Edit(_) | Action::OpenInfo(_)
    )
}

/// Who runs an action pressed in a chat's window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The window it was pressed in.
    Here,
    /// The main window, which comes forward to show the result.
    Main,
    /// The process: nothing about it is shown in the main window alone.
    App,
    /// Nobody: it is about lists and pages only the main window has.
    Nowhere,
}

/// Where an action pressed in the window of chat `own` runs.
pub fn route(action: &Action, own: Option<&str>) -> Route {
    if let Some((account, chat)) = opens(action) {
        return if account.is_none() && own == Some(chat) {
            Route::Here
        } else {
            Route::Main
        };
    }
    match action {
        // One call at a time, and the main window has its surface.
        Action::StartCall(_)
        | Action::StartVideoCall(_)
        | Action::CallWithoutProxy { .. }
        | Action::JoinCallLink { .. }
        | Action::PickCall { .. }
        | Action::AnswerCall
        | Action::AnswerCallWithoutProxy(..)
        | Action::DeclineCall
        | Action::HangupCall
        | Action::ReturnToCall
        // Pages, lists and forms only the main window has.
        | Action::ToggleSettings
        | Action::Open(Page::Settings | Page::Wallpaper)
        | Action::OpenCommunity(_)
        | Action::OpenStatusSender(_)
        | Action::MessageYourself
        | Action::NewContact { .. }
        | Action::ReplyPrivately { .. }
        | Action::StartNewGroup
        | Action::AddGroupMembers
        | Action::SetProfile { .. }
        | Action::PickProfilePicture
        | Action::ShowUpdate
        | Action::DownloadUpdate
        | Action::InstallUpdate
        | Action::AppLockForm(_)
        | Action::SubmitAppLockForm
        | Action::PairWithPhone(_)
        | Action::Unlink
        | Action::StartOverArchive
        | Action::AddAccount
        | Action::RemoveAccount(_)
        | Action::ClearMediaCache(_)
        | Action::ClearCallLog(_)
        | Action::ShowWindow => Route::Main,
        Action::OpenUrl(url) if crate::safety::call_link(url).is_some() => Route::Main,
        Action::ShowDialog(dialog) if belongs_to_main(dialog) => Route::Main,
        Action::SetCallMuted(_)
        | Action::SetCallSpeakerMuted(_)
        | Action::SetCallCamera(_)
        | Action::SetCallMicrophone(_)
        | Action::SetCallSpeaker(_)
        | Action::SetCallCameraDevice(_)
        | Action::LeaveCallSurface
        | Action::ToggleCallFullscreen
        | Action::SetTheme(_)
        | Action::SetFont(_)
        | Action::SetCustomTitlebar(_)
        | Action::SetInterfaceLanguage(_)
        | Action::SetCustomTheme(_)
        | Action::SetWallpaperColor(_)
        | Action::SetWallpaperDoodles(_)
        | Action::PickWallpaperImage
        | Action::RemoveWallpaperImage
        | Action::ReloadThemes
        | Action::SettingsChanged
        | Action::SetStartWithSystem(_)
        | Action::SetNotificationSound { .. }
        | Action::PickNotificationSound { .. }
        | Action::PickDownloadFolder
        | Action::SetDownloadFolder(_)
        | Action::SetKeepChatsArchived(_)
        | Action::SetProxy(_)
        | Action::SetPreferredDevice(..)
        | Action::SetAutoLock(_)
        | Action::SetShortcutHints(_)
        | Action::DismissChatLockHint
        | Action::CheckForUpdates
        | Action::CloseUpdate
        | Action::ZoomBy(_)
        | Action::ResetZoom
        | Action::LockApp
        | Action::UnlockApp
        | Action::ForgotAppPassword(_)
        | Action::UnlinkLockedApp
        | Action::SetAccountNotifications(..)
        | Action::HideWindow
        | Action::Quit => Route::App,
        Action::Open(_)
        | Action::NavigateBack
        | Action::NavigateForward
        | Action::CloseChat
        | Action::OpenChatWindow(_)
        | Action::ShowNewCall(_)
        | Action::MarkAllRead
        | Action::FocusChatList
        | Action::FocusSearch
        | Action::FocusSettingsSearch
        | Action::SearchSettings(_)
        | Action::Search(_)
        | Action::ToggleSidebar
        | Action::SetChatFilter(_)
        | Action::SetCallFilter(_)
        | Action::SelectLabel(_)
        | Action::SelectCommunity(_)
        | Action::ShowArchived(_)
        | Action::ToggleStarred
        | Action::ShowAllUnread(_)
        | Action::OpenLockedFolder
        | Action::UnlockLockedFolder(_)
        | Action::CloseLockedFolder
        | Action::SwitchAccount(_)
        | Action::CycleAccount(_)
        | Action::CancelAddAccount => Route::Nowhere,
        _ => Route::Here,
    }
}

/// Whether a dialog is about something a chat's window does not show: another
/// chat, the account, the app or the call.
fn belongs_to_main(dialog: &Dialog) -> bool {
    matches!(
        dialog,
        Dialog::NewChat
            | Dialog::NewContact
            | Dialog::UnlockLockedChats
            | Dialog::BlockedContacts
            | Dialog::Labels
            | Dialog::PairWithPhone
            | Dialog::ConfirmUnlink
            | Dialog::ConfirmRemoveAccount(_)
            | Dialog::ConfirmClearMediaCache(_)
            | Dialog::ConfirmClearCallLog(_)
            | Dialog::ConfirmStartOver
            | Dialog::AddGroupMembers(_)
            | Dialog::About
            | Dialog::ConfirmCallWithoutProxy { .. }
            | Dialog::ConfirmJoinCallLink { .. }
    )
}

/// What decides which of an account's windows takes an answer from its
/// worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner<'a> {
    /// The main window: it is about the account, its lists or the app.
    Main,
    /// The window that shows this chat, else the main one.
    Chat(&'a str),
    /// The window whose info panel is about this chat, else the one that
    /// shows it.
    Info(&'a str),
    /// The window that asked with this number, else nobody.
    Request(u64),
    /// The window this file is staged in.
    Attachment(AttachmentId),
    /// The window that asked about this invitation.
    Invite(&'a InviteTarget),
    /// The window that exports a chat.
    Export,
    /// The window in use.
    Front,
}

/// Which of an account's windows `event` belongs to.
pub fn owner(event: &Event) -> Owner<'_> {
    match event {
        Event::InteractiveReplyState { chat, .. }
        | Event::PollCreated { chat, .. }
        | Event::ForwardLimit {
            from_chat: chat, ..
        }
        | Event::PollVoted { chat, .. }
        | Event::Stars { chat, .. }
        | Event::StarChanged { chat, .. }
        | Event::ChatHits { chat, .. }
        | Event::ChatMedia { chat, .. }
        | Event::Pins { chat, .. }
        | Event::PinChanged { chat, .. }
        | Event::Messages { chat, .. }
        | Event::HistoryUnavailable { chat, .. }
        | Event::Picked { chat, .. }
        | Event::Incoming { chat, .. }
        | Event::ReadElsewhere { chat, .. }
        | Event::Typing { chat, .. }
        | Event::MessageDeleted { chat, .. }
        | Event::ChatRemoved { chat }
        | Event::ChatCleared { chat, .. }
        | Event::Media { chat, .. }
        | Event::DownloadProgress { chat, .. }
        | Event::UploadProgress { chat, .. }
        | Event::Motion { chat, .. }
        | Event::OlderFetched { chat, .. }
        | Event::ChatSoundPicked { chat, .. }
        | Event::SendRefused { chat, .. }
        | Event::EditRefused { chat, .. }
        | Event::GroupSaving { chat, .. }
        | Event::TimerSaving { chat, .. } => Owner::Chat(chat),
        Event::ChatUpdated(chat) => Owner::Chat(&chat.id),
        Event::MessageUpdated(message) => Owner::Chat(&message.chat),
        Event::Receipts(receipts) => Owner::Chat(&receipts.chat),
        Event::GroupInviteLink { chat, .. }
        | Event::GroupPermissionSaved { chat, .. }
        | Event::GroupMemberChanged { chat, .. } => Owner::Info(chat),
        Event::ChatSearchFailed(request)
        | Event::ChatShared { request, .. }
        | Event::Gifs { request, .. }
        | Event::StickerPicture { request, .. }
        | Event::StickerPackPreview { request, .. } => Owner::Request(*request),
        Event::PicturePreviewReady { target, .. }
        | Event::PictureInspected { target, .. }
        | Event::PictureSampled { target, .. }
        | Event::PictureEdited { target, .. } => Owner::Attachment(*target),
        Event::InvitePreview { target, .. } | Event::InviteJoined { target, .. } => {
            Owner::Invite(target)
        }
        Event::ChatExportProgress { .. } | Event::ChatExportFinished { .. } => Owner::Export,
        Event::Info(_)
        | Event::Error(_)
        | Event::ClipboardImage(_)
        | Event::Blocklist { error: Some(_), .. } => Owner::Front,
        _ => Owner::Main,
    }
}

/// What asking for a chat in its own window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// It has one: that window comes forward.
    Raise(u64),
    Open,
    /// The chat is gone, locked, or no conversation at all.
    Refuse,
}

/// `shown_by` is the chat's window, if it has one.
pub fn place(shown_by: Option<u64>, can_show: bool) -> Place {
    match (shown_by, can_show) {
        (_, false) => Place::Refuse,
        (Some(window), true) => Place::Raise(window),
        (None, true) => Place::Open,
    }
}

/// What a chat's window stands on, checked every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The reader closed it.
    pub closed: bool,
    /// Its account is still here and linked.
    pub linked: bool,
    /// Its chat is still one it may show.
    pub can_show: bool,
}

/// What happens to a chat's window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Stay,
    /// It closes, and what was typed goes back to the chat's draft.
    Close,
    /// It closes, and its account has no chat left to keep a draft for.
    Discard,
}

pub fn fate(standing: Standing) -> Fate {
    if !standing.linked {
        Fate::Discard
    } else if standing.closed || !standing.can_show {
        Fate::Close
    } else {
        Fate::Stay
    }
}

/// What this desktop, and what is set, leave to do with a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktop {
    /// It can hide a window and show it again, which Wayland cannot.
    pub hides: bool,
    /// ZapFast runs on without a window: the tray or the Dock brings one
    /// back.
    pub stays: bool,
}

/// What becomes of the window eframe runs on, the main one unless a chat's
/// took its place. The others are gone with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    Keep,
    /// It hides where it is, and the others stay as they are.
    Hide,
    /// Every window is closed and made again at once, the main one only if
    /// it is not closed: else a chat's takes its place.
    Rebuild,
    /// It closes, and ZapFast runs on without a window.
    Leave,
    /// It closes, and ZapFast ends.
    Quit,
    /// The main window comes back.
    Show,
}

/// Closing the main window, or hiding it, with `others` still open.
pub fn main_closes(others: bool, desktop: Desktop) -> Root {
    match (others, desktop) {
        (true, Desktop { hides: true, .. }) => Root::Hide,
        (true, Desktop { hides: false, .. }) => Root::Rebuild,
        (false, Desktop { stays: true, .. }) => Root::Leave,
        (false, Desktop { stays: false, .. }) => Root::Quit,
    }
}

/// The chats' windows that are left while the main one is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub any: bool,
    /// One of them is in the main window's place.
    pub in_place: bool,
    /// The last to go was closed by the reader, not with its chat.
    pub dismissed: bool,
}

/// What follows once a chat's window went while the main one is closed.
pub fn chat_closes(left: Left, desktop: Desktop) -> Root {
    if left.any {
        if desktop.hides || left.in_place {
            Root::Keep
        } else {
            Root::Rebuild
        }
    } else if desktop.stays {
        Root::Leave
    } else if left.dismissed {
        Root::Quit
    } else {
        // A chat that was deleted or locked must not end ZapFast.
        Root::Show
    }
}

/// Where the main window is, or the chat's in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainIs {
    Open,
    /// Closed or hidden, with chats' windows open.
    Closed,
    /// There is no window at all.
    Gone,
}

/// How a window that is to be shown comes forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// The shell makes it.
    Make,
    /// It was hidden where it is.
    Unhide,
    /// Every window is closed and made again at once, as a Wayland
    /// compositor gives the focus only to a window that is new.
    Rebuild,
    /// It asks for attention: reopening it would reopen the others.
    Ask,
    Raise,
}

/// Showing the main window, or the chat's in its place, with `others` open
/// besides it.
pub fn root_shows(root: MainIs, others: bool, hides: bool) -> Showing {
    match (root, hides) {
        (MainIs::Gone, _) => Showing::Make,
        (MainIs::Closed, true) => Showing::Unhide,
        (MainIs::Closed, false) => Showing::Rebuild,
        (MainIs::Open, true) => Showing::Raise,
        (MainIs::Open, false) if others => Showing::Ask,
        (MainIs::Open, false) => Showing::Rebuild,
    }
}

/// The size a window is made with the next time: the one it was made with,
/// `asked`, until the reader resizes it. Some Wayland desktops give a window
/// less than it asked for, by the height of the title bar drawn in it, so
/// asking for the size it got would make it smaller every time. `last` and
/// `now` are the sizes of its last two frames; before it `settled`, only the
/// desktop changes them.
pub fn next_size(
    asked: egui::Vec2,
    last: egui::Vec2,
    now: egui::Vec2,
    settled: bool,
) -> egui::Vec2 {
    if settled && now != last { now } else { asked }
}

#[cfg(test)]
mod tests {
    use super::*;

    const X11: Desktop = Desktop {
        hides: true,
        stays: false,
    };
    const X11_TRAY: Desktop = Desktop {
        hides: true,
        stays: true,
    };
    const WAYLAND: Desktop = Desktop {
        hides: false,
        stays: false,
    };
    const WAYLAND_TRAY: Desktop = Desktop {
        hides: false,
        stays: true,
    };

    fn account(id: &str) -> AccountId {
        AccountId(id.to_owned())
    }

    /// Everything that brings a chat on screen, for `chat`.
    fn opening(chat: &str) -> Vec<Action> {
        let chat = chat.to_owned();
        vec![
            Action::OpenChat(chat.clone()),
            Action::StartChat {
                id: chat.clone(),
                name: "Ann".to_owned(),
                dismiss_dialog: false,
            },
            Action::OpenMessage {
                chat: chat.clone(),
                message: "m".to_owned(),
            },
            Action::PrefillComposer {
                chat,
                text: "hi".to_owned(),
            },
        ]
    }

    #[test]
    fn a_window_keeps_the_size_it_asked_for_until_it_is_resized() {
        let [asked, got, resized] = [720.0, 685.0, 500.0].map(|height| egui::vec2(480.0, height));
        assert_eq!(next_size(asked, asked, got, false), asked);
        assert_eq!(next_size(asked, got, got, true), asked);
        assert_eq!(next_size(asked, got, resized, true), resized);
        assert_eq!(next_size(resized, resized, resized, true), resized);
    }

    #[test]
    fn a_window_opens_only_its_own_chat_itself() {
        for action in opening("a") {
            assert_eq!(opens(&action), Some((None, "a")));
            assert_eq!(route(&action, Some("a")), Route::Here, "{action:?}");
            assert_eq!(route(&action, Some("b")), Route::Main, "{action:?}");
            assert_eq!(route(&action, None), Route::Main, "{action:?}");
        }
        // The same chat may exist in another account.
        let unread = Action::OpenUnreadIn {
            account: account("work"),
            chat: "a".to_owned(),
        };
        assert_eq!(opens(&unread), Some((Some(&account("work")), "a")));
        assert_eq!(route(&unread, Some("a")), Route::Main);
    }

    #[test]
    fn actions_run_in_the_window_that_can_show_them() {
        let chat = || "a".to_owned();
        let table = [
            (Action::Reply("m".to_owned()), Route::Here),
            (Action::OpenChatSearch, Route::Here),
            (Action::OpenInfo(chat()), Route::Here),
            (Action::StartRecording, Route::Here),
            (Action::CloseWindow, Route::Here),
            (Action::ShowDialog(Dialog::Shortcuts), Route::Here),
            (Action::ShowDialog(Dialog::CreatePoll(chat())), Route::Here),
            (
                Action::ShowDialog(Dialog::ConfirmClearChat(chat())),
                Route::Here,
            ),
            (
                Action::OpenUrl("https://example.com".to_owned()),
                Route::Here,
            ),
            (
                Action::OpenUrl("https://call.whatsapp.com/voice/AbCdEf1234567890".to_owned()),
                Route::Main,
            ),
            (Action::StartCall(chat()), Route::Main),
            (Action::ToggleSettings, Route::Main),
            (Action::Open(Page::Settings), Route::Main),
            (Action::Open(Page::Calls), Route::Nowhere),
            (Action::ShowDialog(Dialog::NewChat), Route::Main),
            (
                Action::ShowDialog(Dialog::AddGroupMembers(chat())),
                Route::Main,
            ),
            (
                Action::ReplyPrivately {
                    chat: chat(),
                    message: "m".to_owned(),
                },
                Route::Main,
            ),
            (Action::ZoomBy(0.1), Route::App),
            (Action::LockApp, Route::App),
            (Action::Quit, Route::App),
            (Action::CloseChat, Route::Nowhere),
            (Action::OpenChatWindow(chat()), Route::Nowhere),
            (Action::Search("x".to_owned()), Route::Nowhere),
            (Action::CycleAccount(1), Route::Nowhere),
            (Action::NavigateBack, Route::Nowhere),
        ];
        for (action, expected) in table {
            assert_eq!(route(&action, Some("a")), expected, "{action:?}");
        }
    }

    #[test]
    fn answers_go_to_the_window_they_are_about() {
        let chat = || "a".to_owned();
        let invite = InviteTarget::Link("code".to_owned());
        let table = [
            (
                Event::Typing {
                    chat: chat(),
                    sender: "s".to_owned(),
                    activity: None,
                },
                Owner::Chat("a"),
            ),
            (
                Event::Messages {
                    chat: chat(),
                    messages: Vec::new(),
                    older: false,
                    complete: true,
                },
                Owner::Chat("a"),
            ),
            (Event::ChatSearchFailed(4), Owner::Request(4)),
            (
                Event::Gifs {
                    query: String::new(),
                    offset: 0,
                    request: 7,
                    results: Err(crate::model::GifError {
                        message: String::new(),
                        bad_key: false,
                    }),
                },
                Owner::Request(7),
            ),
            (
                Event::PictureEdited {
                    target: 3,
                    result: Err(String::new()),
                },
                Owner::Attachment(3),
            ),
            (
                Event::InvitePreview {
                    target: invite.clone(),
                    result: Err(String::new()),
                },
                Owner::Invite(&invite),
            ),
            (Event::Error("no".to_owned()), Owner::Front),
            (Event::Chats(Vec::new()), Owner::Main),
            (Event::Syncing(true), Owner::Main),
        ];
        for (event, expected) in &table {
            assert_eq!(owner(event), *expected, "{event:?}");
        }
    }

    #[test]
    fn a_chat_gets_one_window() {
        assert_eq!(place(None, true), Place::Open);
        assert_eq!(place(Some(2), true), Place::Raise(2));
        assert_eq!(place(None, false), Place::Refuse);
        assert_eq!(place(Some(2), false), Place::Refuse);
    }

    #[test]
    fn a_window_goes_with_its_chat_and_keeps_the_draft_while_it_can() {
        let stands = Standing {
            closed: false,
            linked: true,
            can_show: true,
        };
        assert_eq!(fate(stands), Fate::Stay);
        for (standing, expected) in [
            (
                Standing {
                    closed: true,
                    ..stands
                },
                Fate::Close,
            ),
            (
                Standing {
                    can_show: false,
                    ..stands
                },
                Fate::Close,
            ),
            (
                Standing {
                    linked: false,
                    ..stands
                },
                Fate::Discard,
            ),
            (
                Standing {
                    closed: true,
                    linked: false,
                    can_show: false,
                },
                Fate::Discard,
            ),
        ] {
            assert_eq!(fate(standing), expected, "{standing:?}");
        }
    }

    #[test]
    fn the_main_window_closes_without_the_chats() {
        for (others, desktop, expected) in [
            (true, X11, Root::Hide),
            (true, X11_TRAY, Root::Hide),
            (true, WAYLAND, Root::Rebuild),
            (true, WAYLAND_TRAY, Root::Rebuild),
            // On its own it closes as it always has.
            (false, X11, Root::Quit),
            (false, X11_TRAY, Root::Leave),
            (false, WAYLAND, Root::Quit),
            (false, WAYLAND_TRAY, Root::Leave),
        ] {
            assert_eq!(main_closes(others, desktop), expected, "{desktop:?}");
        }
    }

    #[test]
    fn the_last_chat_to_close_takes_zapfast_along_unless_it_stays() {
        let others = Left {
            any: true,
            in_place: false,
            dismissed: true,
        };
        let in_place = Left {
            in_place: true,
            ..others
        };
        let none = Left {
            any: false,
            ..others
        };
        let gone = Left {
            dismissed: false,
            ..none
        };
        for (left, desktop, expected) in [
            (others, X11, Root::Keep),
            (others, X11_TRAY, Root::Keep),
            // The one in the main window's place closed: the next takes it.
            (others, WAYLAND, Root::Rebuild),
            (others, WAYLAND_TRAY, Root::Rebuild),
            (in_place, WAYLAND, Root::Keep),
            (in_place, WAYLAND_TRAY, Root::Keep),
            (none, X11, Root::Quit),
            (none, WAYLAND, Root::Quit),
            (none, X11_TRAY, Root::Leave),
            (none, WAYLAND_TRAY, Root::Leave),
            (gone, X11, Root::Show),
            (gone, WAYLAND, Root::Show),
            (gone, X11_TRAY, Root::Leave),
            (gone, WAYLAND_TRAY, Root::Leave),
        ] {
            assert_eq!(chat_closes(left, desktop), expected, "{left:?} {desktop:?}");
        }
    }

    #[test]
    fn the_main_window_comes_back_from_where_it_is() {
        for (main, others, hides, expected) in [
            (MainIs::Gone, false, true, Showing::Make),
            (MainIs::Gone, false, false, Showing::Make),
            (MainIs::Closed, true, true, Showing::Unhide),
            (MainIs::Closed, true, false, Showing::Rebuild),
            // The last chat's window went, and the main one comes instead.
            (MainIs::Closed, false, true, Showing::Unhide),
            (MainIs::Closed, false, false, Showing::Rebuild),
            (MainIs::Open, false, true, Showing::Raise),
            (MainIs::Open, true, true, Showing::Raise),
            (MainIs::Open, false, false, Showing::Rebuild),
            (MainIs::Open, true, false, Showing::Ask),
        ] {
            assert_eq!(
                root_shows(main, others, hides),
                expected,
                "{main:?} {others} {hides}"
            );
        }
    }
}
