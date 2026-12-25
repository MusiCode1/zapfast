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

use super::actions::Ask;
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
    /// Someone is reading the chat it shows: it had the keyboard in its last
    /// frame, on the conversation.
    pub reading: bool,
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
        | Event::ChatHits { chat, .. }
        | Event::Messages { chat, .. }
        | Event::HistoryUnavailable { chat, .. } => shows(chat),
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
        Event::PollCreated { chat, .. } => {
            matches!(&app.dialog, Some(Dialog::CreatePoll(shown)) if shown == chat)
        }
        Event::ChatExportFinished { .. } => matches!(app.dialog, Some(Dialog::ExportChat { .. })),
        Event::InvitePreview { target, .. } | Event::InviteJoined { target, .. } => app
            .invite
            .as_ref()
            .is_some_and(|invite| &invite.target == target),
        Event::ContactReady { .. } | Event::ContactFailed { .. } => {
            matches!(app.dialog, Some(Dialog::NewContact))
        }
        Event::StickerPackPreview(_) => app.sticker_preview_pending,
        // The info panel's lists and the answers to what it asked.
        Event::ChatShared { request, .. } => {
            app.info_media_pending && app.info_media_request == *request
        }
        Event::GroupInviteLink { chat, .. } => app
            .info_invite
            .as_ref()
            .is_some_and(|(shown, _)| shown == chat),
        Event::GroupPermissionSaved { chat, .. } | Event::GroupMemberChanged { chat, .. } => {
            about(chat)
        }
        Event::Receipts(receipts) => {
            app.receipts_watch.as_ref().is_some_and(|(chat, message)| {
                *chat == receipts.chat && *message == receipts.message
            })
        }
        Event::GroupMembersAdded { chat, .. } => {
            matches!(&app.dialog, Some(Dialog::AddGroupMembers(shown)) if shown == chat)
        }
        Event::GroupCreated { .. } | Event::NewGroupPicture(_) => {
            matches!(app.dialog, Some(Dialog::NewChat))
        }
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
        Event::ChatSharedChanged(chat) => {
            app.info.as_ref().is_some_and(|info| &info.chat == chat)
        }
        Event::MessageDeleted { chat, .. } => view.open == Some(chat.as_str()),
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
        _ => None,
    }
}

/// What an event answers that does not say who asked.
pub fn answers(event: &Event) -> Option<Ask> {
    match event {
        Event::StickerPicture { .. } => Some(Ask::StickerPicture),
        _ => None,
    }
}

/// Whether a message that came in is read as it comes, in this window: the
/// main window then does not notify of it.
pub fn read_here(view: &View<'_>, event: &Event) -> bool {
    match event {
        Event::Incoming { chat, .. } => view.reading && view.open == Some(chat.as_str()),
        _ => false,
    }
}

/// The message, without its notification.
pub fn unnoticed(event: Event) -> Event {
    match event {
        Event::Incoming { chat, message, .. } => Event::Incoming {
            chat,
            message,
            notify: false,
        },
        event => event,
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
            reading: false,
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
            messages: Vec::new(),
            truncated: false,
        };
        assert!(wants(&view(&app, &account, Some("ada")), &hits));
        assert!(!wants(&view(&app, &account, Some("bob")), &hits));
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
    fn a_message_read_in_a_window_is_not_notified() {
        let app = app();
        let account = account();
        let incoming = |notify| Event::Incoming {
            chat: "ada".to_owned(),
            message: Box::new(crate::archive::tests::message("ada", "m", 1, false)),
            notify,
        };
        let mut reading = view(&app, &account, Some("ada"));
        reading.reading = true;
        assert!(read_here(&reading, &incoming(true)));
        assert!(!read_here(&view(&app, &account, Some("ada")), &incoming(true)));
        assert!(!wants(&reading, &incoming(true)));
        assert!(matches!(
            unnoticed(incoming(true)),
            Event::Incoming { notify: false, .. }
        ));
    }

    #[test]
    fn a_sticker_picture_answers_whoever_asked() {
        let picture = Event::StickerPicture {
            path: std::path::PathBuf::from("a.png"),
            width: 1,
            height: 1,
            transparent: false,
        };
        assert_eq!(answers(&picture), Some(Ask::StickerPicture));
        assert_eq!(answers(&Event::Link(LinkStatus::Connected)), None);
    }
}
