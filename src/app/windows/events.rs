//! Which window an event from an account's worker belongs to. Pure: it
//! reads an event and what a window is waiting for, and changes nothing.
//!
//! Every event reaches the main window, which keeps each account's chats,
//! drafts and lists, and the extra windows read those as they draw. What a
//! window holds of its own is its composer and its dialogs: the files staged
//! there, the picture being edited, the GIF search, the chat search. An
//! event that answers one of those goes to the window that asked.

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
    /// It had the keyboard in its last frame.
    pub focused: bool,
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
    match event {
        // Asked for in the chat on screen.
        Event::Picked { chat, .. }
        | Event::SendRefused { chat, .. }
        | Event::ChatHits { chat, .. } => shows(chat),
        // Someone reading the chat in this window is not notified of it.
        Event::Incoming { chat, .. } => view.focused && shows(chat),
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
        _ => false,
    }
}

/// Whether this window uses the event too, beside the main window.
pub fn shares(view: &View<'_>, event: &Event) -> bool {
    match event {
        Event::GifAnimated { id, .. } => view.app.gif_results.iter().any(|gif| &gif.id == id),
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
        _ => None,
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
            focused: false,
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
}
