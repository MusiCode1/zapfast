//! Which window an event from an account's worker belongs to. Pure: it
//! reads an event and what a window is waiting for, and changes nothing.
//!
//! Every event reaches the main window, which keeps each account's chats,
//! drafts and lists, and the extra windows read those as they draw. What a
//! window holds of its own is the chat on screen and what is about it, its
//! composer and its dialogs: the files staged there, the picture being
//! edited, the searches, the info panel. An event about one of those goes to
//! the window that holds it, which keeps the account's lists up to date as
//! the main window would.

use crate::app::{App, AttachmentId, LinkPreviewState};
use crate::backend::{Event, LinkStatus};
use crate::model::{AccountId, ChatId, Dialog};

/// One window as an event sees it.
pub struct View<'a> {
    pub app: &'a App,
    /// The account it shows. The window's own `App` holds a stand-in while
    /// the account is not lent to it, so it is named here.
    pub account: &'a AccountId,
    /// The chat it shows, for the same reason.
    pub open: Option<&'a str>,
    /// What the chat list's search looks for there, for the same reason.
    pub search: &'a str,
    /// The group the window's New chat dialog waits to be made, for the
    /// same reason.
    pub new_group_request: Option<u64>,
    /// The last chat export, and number lookup for a new contact, asked for
    /// in the window. The account runs one of each at a time, whichever
    /// window asks.
    pub asked_export: Option<u64>,
    pub asked_contact: Option<u64>,
}

/// What an event takes away from every window that shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gone {
    /// A chat that no longer exists: its draft goes with it.
    Chat(ChatId),
    /// The account was unlinked: every draft goes.
    Account,
}

pub fn gone(event: &Event) -> Option<Gone> {
    match event {
        Event::ChatRemoved { chat } => Some(Gone::Chat(chat.clone())),
        Event::Link(LinkStatus::LoggedOut) => Some(Gone::Account),
        _ => None,
    }
}

/// Whether the event answers this window, and not the main window.
pub fn wants(view: &View<'_>, event: &Event) -> bool {
    let app = view.app;
    let shows = |chat: &str| view.open == Some(chat);
    let about = |chat: &str| app.info.as_ref().is_some_and(|info| info.chat == chat);
    match event {
        // Asked for in the chat on screen, or about it: the window keeps the
        // chat's messages and its scroll as the main window would.
        Event::Picked { chat, .. }
        | Event::SendRefused { chat, .. }
        | Event::EditRefused { chat, .. }
        | Event::ChatHits { chat, .. }
        | Event::Messages { chat, .. }
        | Event::HistoryUnavailable { chat, .. } => shows(chat),
        // It names its search by number alone.
        Event::ChatSearchFailed(request) => {
            app.chat_search_pending && app.chat_search_request == *request
        }
        Event::Gifs { request, .. } => app.gif_pending && app.gif_request == *request,
        Event::LinkPreview { url, .. } => app.composer_preview.as_ref().is_some_and(|asked| {
            &asked.account == view.account
                && &asked.url == url
                && asked.state == LinkPreviewState::Loading
        }),
        Event::PicturePreviewReady { target, .. }
        | Event::PictureInspected { target, .. }
        | Event::PictureSampled { target, .. }
        | Event::PictureEdited { target, .. } => holds(app, *target),
        Event::ChatMedia { chat, .. } => app.viewer_media_chat.as_deref() == Some(chat.as_str()),
        Event::ForwardLimit {
            from_chat,
            messages,
            ..
        } => matches!(
            &app.dialog,
            Some(Dialog::Forward { chat, messages: shown }) if chat == from_chat && shown == messages
        ),
        Event::ChatExportFinished { request, .. } => view.asked_export == Some(*request),
        Event::InvitePreview { target, .. } | Event::InviteJoined { target, .. } => app
            .invite
            .as_ref()
            .is_some_and(|invite| &invite.target == target),
        Event::ContactReady { request, .. } | Event::ContactFailed { request, .. } => {
            view.asked_contact == Some(*request)
        }
        Event::StickerPackPreview(_) => app.sticker_preview_pending,
        // The info panel's lists and the answers to what it asked.
        Event::ChatShared { request, .. } => {
            app.info_media_pending && app.info_media_request == *request
        }
        Event::GroupPermissionSaved { chat, .. } | Event::GroupMemberChanged { chat, .. } => {
            about(chat)
        }
        Event::GroupCreated { request, .. } => view.new_group_request == Some(*request),
        // A poll made, members added and a new group's picture come back
        // without saying who asked: only the main window asks for them.
        _ => false,
    }
}

/// Whether this window uses the event too, beside the main window. It gets
/// a copy first, while what the event changes is still there to be seen.
pub fn shares(view: &View<'_>, event: &Event) -> bool {
    let app = view.app;
    match event {
        Event::GifAnimated { id, .. } => app.gif_results.iter().any(|gif| &gif.id == id),
        Event::SearchHits { query, .. } => {
            !query.is_empty() && view.search.trim() == query.as_str()
        }
        Event::ChatSharedChanged(chat) => app.info.as_ref().is_some_and(|info| &info.chat == chat),
        Event::MessageDeleted { chat, .. } => view.open == Some(chat.as_str()),
        // Every window of the account: a confirmation open there to clear
        // the chat again would take what arrived since, and its search hits
        // and its quote or edit would point at messages that are gone.
        Event::ChatCleared { .. } => true,
        // The group's invite link, wherever its info panel shows it: one
        // window may ask for it, or reset it, while another shows it too.
        Event::GroupInviteLink { chat, .. } => app
            .info_invite
            .as_ref()
            .is_some_and(|(shown, _)| shown == chat),
        // The receipts of a group message, wherever its info is open: the
        // worker follows one message for all of the account's windows.
        Event::Receipts(receipts) => app
            .receipts_watch
            .as_ref()
            .is_some_and(|(chat, message)| *chat == receipts.chat && *message == receipts.message),
        _ => false,
    }
}

/// A copy of an event that more than one window uses.
pub fn copy(event: &Event) -> Option<Event> {
    match event {
        Event::GifAnimated { id, path } => Some(Event::GifAnimated {
            id: id.clone(),
            path: path.clone(),
        }),
        Event::SearchHits { query, messages } => Some(Event::SearchHits {
            query: query.clone(),
            messages: messages.clone(),
        }),
        Event::ChatSharedChanged(chat) => Some(Event::ChatSharedChanged(chat.clone())),
        Event::MessageDeleted { chat, id } => Some(Event::MessageDeleted {
            chat: chat.clone(),
            id: id.clone(),
        }),
        Event::ChatCleared {
            chat,
            through,
            delete_starred,
            kept_starred,
        } => Some(Event::ChatCleared {
            chat: chat.clone(),
            through: *through,
            delete_starred: *delete_starred,
            kept_starred: *kept_starred,
        }),
        Event::Receipts(receipts) => Some(Event::Receipts(receipts.clone())),
        Event::GroupInviteLink {
            chat,
            reset,
            result,
        } => Some(Event::GroupInviteLink {
            chat: chat.clone(),
            reset: *reset,
            result: result.clone(),
        }),
        _ => None,
    }
}

/// Whether the event files a call in a chat's history: the Calls page, in
/// whichever window shows it, then reads its list again.
pub fn files_a_call(event: &Event) -> bool {
    match event {
        Event::Messages { messages, .. } => messages
            .iter()
            .any(|message| matches!(message.content, crate::model::Content::Call { .. })),
        _ => false,
    }
}

/// Whether the attachment is this window's: staged in its composer, or the
/// picture its editor is open on, reading or saving.
fn holds(app: &App, id: AttachmentId) -> bool {
    app.pending.iter().any(|staged| staged.id == id)
        || app.picture_inspecting == Some(id)
        || app
            .picture_edit
            .as_ref()
            .is_some_and(|edit| edit.target == id)
        || app.picture_applying.contains_key(&id)
        || app.picture_unsaved.contains_key(&id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppDirs;
    use crate::settings::Settings;

    fn app() -> App {
        let root =
            std::env::temp_dir().join(format!("zapfast-extra-windows-{}", std::process::id()));
        App::headless(AppDirs::under(&root), Settings::default()).0
    }

    fn account() -> AccountId {
        AccountId("1".to_owned())
    }

    fn view<'a>(app: &'a App, account: &'a AccountId, open: Option<&'a str>) -> View<'a> {
        View {
            app,
            account,
            open,
            search: "",
            new_group_request: None,
            asked_export: None,
            asked_contact: None,
        }
    }

    #[test]
    fn what_was_asked_in_a_chat_goes_where_the_chat_is() {
        let app = app();
        let account = account();
        let picked = Event::Picked {
            chat: "ada".to_owned(),
            paths: Vec::new(),
            documents: false,
        };
        assert!(wants(&view(&app, &account, Some("ada")), &picked));
        assert!(!wants(&view(&app, &account, Some("bob")), &picked));
        assert!(!wants(&view(&app, &account, None), &picked));
    }

    #[test]
    fn an_edited_picture_goes_to_the_window_saving_it() {
        let mut app = app();
        let account = account();
        let edited = Event::PictureEdited {
            target: 7,
            result: Err(String::new()),
        };
        assert!(!wants(&view(&app, &account, None), &edited));
        app.picture_inspecting = Some(7);
        assert!(wants(&view(&app, &account, None), &edited));
    }

    #[test]
    fn chat_search_hits_go_where_the_chat_is_searched() {
        let app = app();
        let account = account();
        let hits = Event::ChatHits {
            chat: "ada".to_owned(),
            query: "hi".to_owned(),
            from: None,
            until: None,
            request: 1,
            messages: Vec::new(),
            truncated: false,
        };
        assert!(wants(&view(&app, &account, Some("ada")), &hits));
        assert!(!wants(&view(&app, &account, Some("bob")), &hits));
    }

    #[test]
    fn a_failed_chat_search_goes_to_the_window_waiting_for_it() {
        let mut app = app();
        let account = account();
        let failed = Event::ChatSearchFailed(7);
        app.chat_search_request = 7;
        assert!(!wants(&view(&app, &account, Some("ada")), &failed));
        app.chat_search_pending = true;
        assert!(wants(&view(&app, &account, Some("ada")), &failed));
        app.chat_search_request = 8;
        assert!(!wants(&view(&app, &account, Some("ada")), &failed));
    }

    #[test]
    fn a_refused_edit_goes_where_the_chat_is() {
        let app = app();
        let account = account();
        let refused = Event::EditRefused {
            chat: "ada".to_owned(),
            id: "m".to_owned(),
            text: "new".to_owned(),
        };
        assert!(wants(&view(&app, &account, Some("ada")), &refused));
        assert!(!wants(&view(&app, &account, Some("bob")), &refused));
        assert!(!wants(&view(&app, &account, None), &refused));
    }

    #[test]
    fn a_removed_chat_and_an_unlinked_account_take_their_drafts() {
        assert_eq!(
            gone(&Event::ChatRemoved {
                chat: "ada".to_owned()
            }),
            Some(Gone::Chat("ada".to_owned()))
        );
        assert_eq!(
            gone(&Event::Link(LinkStatus::LoggedOut)),
            Some(Gone::Account)
        );
        assert_eq!(gone(&Event::Link(LinkStatus::Connected)), None);
    }

    #[test]
    fn a_gif_animation_is_copied_to_whoever_shows_the_gif() {
        let animated = Event::GifAnimated {
            id: "g".to_owned(),
            path: None,
        };
        assert!(matches!(copy(&animated), Some(Event::GifAnimated { id, .. }) if id == "g"));
        let app = app();
        let account = account();
        assert!(!shares(&view(&app, &account, None), &animated));
    }

    #[test]
    fn a_chat_s_messages_go_where_the_chat_is() {
        let app = app();
        let account = account();
        let page = Event::Messages {
            chat: "ada".to_owned(),
            messages: Vec::new(),
            older: true,
            complete: false,
        };
        assert!(wants(&view(&app, &account, Some("ada")), &page));
        assert!(!wants(&view(&app, &account, Some("bob")), &page));
        let deleted = Event::MessageDeleted {
            chat: "ada".to_owned(),
            id: "m".to_owned(),
        };
        assert!(shares(&view(&app, &account, Some("ada")), &deleted));
        assert!(matches!(copy(&deleted), Some(Event::MessageDeleted { id, .. }) if id == "m"));
    }

    #[test]
    fn search_hits_are_copied_to_the_window_searching_for_them() {
        let app = app();
        let account = account();
        let hits = Event::SearchHits {
            query: "hi".to_owned(),
            messages: Vec::new(),
        };
        let mut searching = view(&app, &account, None);
        searching.search = " hi ";
        assert!(shares(&searching, &hits));
        assert!(!shares(&view(&app, &account, None), &hits));
        assert!(matches!(copy(&hits), Some(Event::SearchHits { query, .. }) if query == "hi"));
    }

    #[test]
    fn shared_media_goes_to_the_window_that_asked_for_it() {
        let mut app = app();
        let account = account();
        let shared = Event::ChatShared {
            request: 7,
            result: Err(String::new()),
        };
        assert!(!wants(&view(&app, &account, None), &shared));
        app.info_media_request = 7;
        app.info_media_pending = true;
        assert!(wants(&view(&app, &account, None), &shared));
    }

    #[test]
    fn a_cleared_chat_is_copied_to_every_window_of_its_account() {
        let app = app();
        let account = account();
        let cleared = Event::ChatCleared {
            chat: "ada".to_owned(),
            through: 5,
            delete_starred: false,
            kept_starred: true,
        };
        assert!(shares(&view(&app, &account, None), &cleared));
        assert!(shares(&view(&app, &account, Some("bob")), &cleared));
        assert!(matches!(
            copy(&cleared),
            Some(Event::ChatCleared {
                chat,
                through: 5,
                delete_starred: false,
                kept_starred: true,
            }) if chat == "ada"
        ));
    }

    #[test]
    fn a_new_group_goes_to_the_window_that_asked_for_it() {
        let app = app();
        let account = account();
        let created = Event::GroupCreated {
            request: 9,
            result: Err(crate::new_group::CreateFailure::NoName),
        };
        assert!(!wants(&view(&app, &account, None), &created));
        let mut asking = view(&app, &account, None);
        asking.new_group_request = Some(9);
        assert!(wants(&asking, &created));
        asking.new_group_request = Some(8);
        assert!(!wants(&asking, &created));
    }

    #[test]
    fn what_only_the_main_window_asks_for_goes_to_it() {
        let mut app = app();
        let account = account();
        app.dialog = Some(Dialog::CreatePoll("ada".to_owned()));
        let poll = Event::PollCreated {
            chat: "ada".to_owned(),
            error: None,
        };
        assert!(!wants(&view(&app, &account, Some("ada")), &poll));
        app.dialog = Some(Dialog::AddGroupMembers("ada".to_owned()));
        let added = Event::GroupMembersAdded {
            chat: "ada".to_owned(),
            result: Err(crate::group_admin::Failure::Offline),
        };
        assert!(!wants(&view(&app, &account, None), &added));
        app.dialog = Some(Dialog::NewChat);
        let picture = Event::NewGroupPicture(Err(String::new()));
        assert!(!wants(&view(&app, &account, None), &picture));
    }

    #[test]
    fn an_export_or_a_lookup_goes_to_the_window_that_asked_for_it() {
        let mut app = app();
        let account = account();
        app.dialog = Some(Dialog::NewContact);
        let ready = Event::ContactReady {
            request: 4,
            id: "1@s.whatsapp.net".to_owned(),
            name: None,
        };
        let failed = Event::ContactFailed {
            request: 4,
            error: String::new(),
        };
        let exported = Event::ChatExportFinished {
            request: 4,
            result: Err(String::new()),
        };
        // An open dialog is not asking: the main window may have asked.
        for event in [&ready, &failed, &exported] {
            assert!(!wants(&view(&app, &account, None), event));
        }
        let mut asking = view(&app, &account, None);
        asking.asked_contact = Some(4);
        asking.asked_export = Some(4);
        for event in [&ready, &failed, &exported] {
            assert!(wants(&asking, event));
        }
        asking.asked_contact = Some(3);
        asking.asked_export = Some(3);
        for event in [&ready, &failed, &exported] {
            assert!(!wants(&asking, event));
        }
    }

    #[test]
    fn an_invite_link_is_copied_to_every_window_showing_it() {
        let mut app = app();
        let account = account();
        let link = Event::GroupInviteLink {
            chat: "group".to_owned(),
            reset: false,
            result: Err(crate::group_admin::Failure::Offline),
        };
        assert!(!shares(&view(&app, &account, None), &link));
        app.info_invite = Some(("group".to_owned(), crate::group_admin::LinkState::Loading));
        assert!(shares(&view(&app, &account, None), &link));
        assert!(!wants(&view(&app, &account, None), &link));
        assert!(matches!(
            copy(&link),
            Some(Event::GroupInviteLink { chat, reset: false, .. }) if chat == "group"
        ));
    }

    #[test]
    fn receipts_are_copied_to_every_window_showing_them() {
        let mut app = app();
        let account = account();
        let receipts = Event::Receipts(crate::model::MessageReceipts {
            chat: "group".to_owned(),
            message: "m".to_owned(),
            recipients: Vec::new(),
        });
        assert!(!shares(&view(&app, &account, None), &receipts));
        app.receipts_watch = Some(("group".to_owned(), "other".to_owned()));
        assert!(!shares(&view(&app, &account, None), &receipts));
        app.receipts_watch = Some(("group".to_owned(), "m".to_owned()));
        assert!(shares(&view(&app, &account, None), &receipts));
        assert!(!wants(&view(&app, &account, None), &receipts));
        assert!(matches!(
            copy(&receipts),
            Some(Event::Receipts(copied)) if copied.message == "m"
        ));
    }

    #[test]
    fn a_filed_call_is_told_apart_from_other_messages() {
        let mut call = crate::archive::tests::message("ada", "c", 1, false);
        let text = crate::archive::tests::message("ada", "t", 1, false);
        assert!(!files_a_call(&Event::Messages {
            chat: "ada".to_owned(),
            messages: vec![text.clone()],
            older: false,
            complete: false,
        }));
        call.content = crate::model::Content::Call {
            video: false,
            status: crate::model::CallStatus::Missed,
            duration: 0,
            group: false,
            participants: None,
        };
        assert!(files_a_call(&Event::Messages {
            chat: "ada".to_owned(),
            messages: vec![text, call],
            older: false,
            complete: false,
        }));
    }
}
