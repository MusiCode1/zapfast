//! What one window shows: its open chat and composer, its dialogs and panels,
//! its scrolling and its selection.
//!
//! [`App`](super::App) has the process: settings, accounts, the tray,
//! notifications, calls and playback. Whatever two windows could each show
//! their own of belongs here.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use super::{
    AttachmentId, CallTexture, ComposerMention, ComposerPreview, DropHover, EditDraft,
    InfoExpanded, InfoFocus, JumpHighlight, PasteKeys, PendingFollow, PendingPaste, ScrollRoute,
    Staged, Sweep, UnreadDivider,
};
use crate::audio::Recorder;
use crate::image_preview::PreviewState;
use crate::model::{
    AccountId, ChatId, ChatMedia, Dialog, Gif, GifError, InfoPanel, MediaState, Message, Page,
    PickerTab, PollDraft, Scroll, StickerPack, StickerShelf, Toast,
};
use crate::nav::History;

/// Where the reader is in a chat's messages, while that is not their end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReadingPlace {
    pub(crate) chat: ChatId,
    /// The first message in view.
    pub(crate) message: String,
    /// How far below the top of the view its row starts; negative when part
    /// of the row is scrolled out.
    pub(crate) top: f32,
    /// Whether a new window still has to go back there.
    pub(crate) resume: bool,
}

/// The state of one window.
pub struct Window {
    /// The chat shown. While its account is off screen, the account keeps it
    /// (`Account::remembered_chat`).
    pub open_chat: Option<ChatId>,
    /// Whether the open chat had a draft when opened. Keep its list priority
    /// stable while the reader types, clears, or sends that draft.
    pub(super) open_draft_priority: bool,
    pub composer: String,
    pub(super) composer_mentions: Vec<ComposerMention>,
    /// The link preview above the composer.
    pub composer_preview: Option<ComposerPreview>,
    /// egui time of the last composer change, while its pause runs.
    pub(super) preview_typed_at: Option<f64>,
    /// The account, chat and composer text the preview watch saw last, to
    /// tell when it changes.
    pub(super) preview_seen: Option<(AccountId, Option<ChatId>, String)>,
    /// Whether attachments were staged when the watch last saw a change, so
    /// staging or removing them makes it look again.
    pub(super) preview_staged: bool,
    /// Byte offset of the `:` starting the active emoji query.
    pub emoji_start: Option<usize>,
    /// Whether the emoji suggestions were drawn last frame. A query can be
    /// active with nothing shown (one letter, or no match), and then Escape
    /// and Tab keep their usual meaning.
    pub emoji_list_shown: bool,
    /// Keyboard-highlighted emoji in suggestions or the full picker.
    pub emoji_selected: usize,
    /// Byte offset of the `@` starting the active mention query.
    pub mention_start: Option<usize>,
    /// Keyboard-highlighted member in the mention suggestions.
    pub mention_selected: usize,
    /// Private quotes kept with their direct chat while switching conversations.
    /// Deletion tombstones prevent refused private sends from reviving a replacement chat.
    /// Account baseline, advanced on unlink without reusing an old destination lifetime.
    /// Reply target in the open chat.
    pub reply_to: Option<crate::model::ReplyTarget>,
    /// A starred row asked to reply: the quote starts once the message it
    /// points at is loaded, because the composer drops a quote whose message
    /// has not arrived yet.
    pub reply_when_loaded: Option<(ChatId, String)>,
    /// Outgoing message being edited.
    pub editing: Option<String>,
    /// What the composer held, set aside while it holds the message being
    /// edited.
    pub(super) edit_draft: Option<EditDraft>,
    pub(super) composing: bool,
    pub(super) last_keystroke: Option<Instant>,
    /// The search pane beside the open chat: its query, day filter and the
    /// matches it lists.
    pub chat_search_open: bool,
    pub chat_search: String,
    /// Matches in the open chat, newest first.
    pub chat_search_hits: Vec<Message>,
    /// Whether the archive held more matches than the pane lists.
    pub chat_search_truncated: bool,
    /// How many matches the pane asks for: a page, and one more for each
    /// **Show older matches**, until the query or day changes.
    pub(super) chat_search_limit: usize,
    /// The latest in-chat search asked for (`App::next_request`): only its
    /// answer counts.
    pub(super) chat_search_request: u64,
    /// Whether an answer for the current query and day is still due.
    pub chat_search_pending: bool,
    /// The result the arrow keys have reached, if any.
    pub chat_search_selected: Option<usize>,
    /// Local day the in-chat search is limited to, if any.
    pub chat_search_day: Option<jiff::civil::Date>,
    /// Month the day filter shows.
    pub chat_search_month: jiff::civil::Date,
    pub chat_search_calendar: bool,
    /// Whether the pane's field should take focus.
    pub focus_chat_search: bool,
    /// The info panel beside the conversation, when open.
    pub info: Option<InfoPanel>,
    /// The listing of the panel's chat, once the worker has answered.
    pub info_media: Option<ChatMedia>,
    /// Whether a listing is on its way from the worker.
    pub info_media_pending: bool,
    /// Whether the chat changed while a listing was on its way, so it is
    /// asked for again once that one is in.
    pub(super) info_media_stale: bool,
    /// The thumbnails the panel has registered with egui, freed when it
    /// closes or a listing drops them, rather than when they fall out of
    /// the resident window.
    pub(crate) info_textures: HashSet<String>,
    /// The texture name of each listed picture, in the listing's order.
    pub(crate) info_uris: Vec<String>,
    /// Texture names a new listing or another chat's left out, freed on
    /// the panel's next frame though the panel stays open.
    pub(crate) info_released: Vec<String>,
    /// The request the panel is waiting for (`App::next_request`); an
    /// earlier one's answer is ignored.
    pub(super) info_media_request: u64,
    /// Whether the worker could not make the listing asked for last.
    pub info_media_failed: bool,
    /// The shown group's members and the current search's matching rows.
    pub(crate) info_members: Option<crate::ui::info::MemberList>,
    /// What the Members page's search holds. It starts empty each time the
    /// page opens.
    pub(crate) info_member_search: String,
    /// The overview's sections opened in full for the chat shown, until the
    /// panel shows another chat or closes.
    pub(crate) info_expanded: InfoExpanded,
    /// The shown group's invite link, asked for when its row is drawn and
    /// dropped with the panel: it is a secret, never kept longer.
    pub info_invite: Option<(ChatId, crate::group_admin::LinkState)>,
    /// The panel control that takes the keyboard on the next frame.
    pub(crate) info_focus: Option<InfoFocus>,
    pub chat_lock_entry: String,
    pub chat_lock_confirm: String,
    pub chat_lock_error: bool,
    pub new_chat_search: String,
    /// What the reader typed to find a contact to send as a card.
    pub send_contact_search: String,
    /// The contact picked there, while the dialog asks before sending it.
    pub send_contact_picked: Option<ChatId>,
    /// Moves focus to the dialog's Send button, or back to its search.
    pub focus_send_contact: bool,
    /// Receipts of the message whose "Message info" is open.
    pub message_receipts: Option<crate::model::MessageReceipts>,
    /// The group message the backend is following receipts for.
    pub(crate) receipts_watch: Option<(ChatId, String)>,
    /// The group invite link being previewed or joined.
    pub invite: Option<crate::model::GroupInvite>,
    /// Where the unread messages began when the open chat was opened.
    pub unread_divider: Option<UnreadDivider>,
    /// Messages selected in a chat, in the chat's order.
    pub selection: Option<(ChatId, Vec<String>)>,
    /// The message a Shift-click range starts from.
    pub(super) selection_anchor: Option<String>,
    /// Messages being swept with the mouse held down, if any.
    pub(crate) sweep: Option<Sweep>,
    /// Whether files are being dragged over the window.
    pub dropping: bool,
    /// Where files being dragged over the window are, when the platform can
    /// say. The window gets no pointer moves during such a drag.
    pub drop_pointer: Option<egui::Pos2>,
    /// The chat that dragged files rest over, so it opens after
    /// [`SPRING_LOAD`] for the drop (as Finder opens a folder).
    pub(super) drop_hover: Option<DropHover>,
    /// Whether a row in the list had the files over it this frame.
    pub(super) drop_hover_seen: bool,
    /// Where dragged files were when they opened a chat, until they move on.
    /// Rows move under files that rest: opening an unread chat, or a new
    /// message, puts another one there, which nobody pointed at.
    pub(super) drop_opened_at: Option<egui::Pos2>,
    /// Where the Ctrl/Cmd+V shortcut stands across frames.
    pub(super) paste_keys: PasteKeys,
    /// The paste the composer menu queued, and the draft that asked for it.
    pub(super) pending_paste: Option<PendingPaste>,
    /// Open emoji, GIF, or sticker picker tab.
    pub picker: Option<PickerTab>,
    /// Picker anchor at the composer button.
    pub picker_anchor: Option<egui::Rect>,
    pub picker_search: String,
    /// Recent emoji as they stood when the emoji picker opened. The row keeps
    /// that order while the picker is open, so the same emoji can be sent
    /// again from where it was; it catches up the next time it opens (#294).
    pub picker_recent: Option<Vec<String>>,
    /// Whether the newly opened picker should focus search.
    pub picker_focus: bool,
    /// Message the full emoji reaction picker is targeting.
    pub reaction_target: Option<(ChatId, String)>,
    /// Control that opened the reaction picker.
    pub reaction_anchor: Option<egui::Rect>,
    /// The reaction picker came from a message's context menu, which stays
    /// open beside it.
    pub reaction_beside_menu: bool,
    /// One-shot: open this message's context menu, by chat and message id,
    /// when its bubble is next drawn. Set by the message list's keys that
    /// open it, and by demo pages; the menu then stays open until it is
    /// closed. A chat or page change drops a request not yet drawn.
    pub open_message_menu: Option<(ChatId, String)>,
    /// The reaction picker came from the message list's E: closing it
    /// returns focus to the list.
    pub reaction_from_list: bool,
    /// Demo/test: keep the open chat's header menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_header_menu: Option<ChatId>,
    /// Demo/test: keep this group member's menu open in the info panel.
    #[cfg(any(test, feature = "demo"))]
    pub open_member_menu: Option<ChatId>,
    /// Demo/test: keep the info panel's disappearing-timer menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_timer_menu: Option<ChatId>,
    /// Demo/test: keep the selection bar's delete menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_selection_delete_menu: bool,
    /// Emoji-grid header to scroll into view.
    pub emoji_jump: Option<&'static str>,
    /// Attachments pending in the composer.
    pub pending: Vec<Staged>,
    /// Whether the single staged photo will be sent as view-once media.
    pub(crate) pending_view_once: bool,
    /// Whether the composer plus menu is open or closing.
    pub composer_tools_open: bool,
    /// The replied message the keys asked to go to while it was not loaded:
    /// the list moves to it once history brings it, and stays put until then.
    pub(super) pending_follow: Option<PendingFollow>,
    /// Active voice recorder.
    pub recording: Option<Recorder>,
    /// The camera, while it is open to take a photo.
    pub camera: Option<crate::camera::Viewfinder>,
    /// The account and chat the camera was opened for, the only ones its
    /// photo goes to: a chat id means something only in its own account.
    pub camera_chat: Option<(AccountId, ChatId)>,
    /// The viewfinder's picture on the GPU.
    pub camera_texture: Option<CallTexture>,
    /// Image currently shown in the native preview.
    pub image_preview: Option<PreviewState>,
    /// The motion photo whose clip plays over it: its chat and message.
    pub motion_playing: Option<(ChatId, String)>,
    /// Sticker currently shown large.
    pub sticker_view: Option<crate::image_preview::StickerPreview>,
    /// Photos and playable videos of the open chat, oldest first, as the viewer
    /// album lists them. Loaded when the viewer opens.
    pub viewer_media: Vec<crate::model::MediaItem>,
    /// Chat whose album `viewer_media` belongs to, so a late answer for another
    /// chat is dropped instead of shown.
    pub viewer_media_chat: Option<ChatId>,
    /// What each viewer item's download is doing, keyed by message id. The
    /// album reaches messages the transcript has not paged in, so their
    /// progress and their failure have nowhere else to live.
    pub viewer_media_state: HashMap<String, MediaState>,
    /// Message bodies registered for transcript copy formatting.
    pub copy_rows: crate::transcript::Rows,
    /// Previous message-list rect used by the selection hook.
    pub selection_view: crate::ui::conversation::SelectionView,
    pub gif_query: String,
    pub gif_results: Vec<Gif>,
    pub gif_next_offset: Option<usize>,
    /// The page of results waited for (`App::next_request`).
    pub(super) gif_request: u64,
    /// GIF ids whose animated preview was requested for the current results.
    pub gif_requested: HashSet<String>,
    /// Whether a GIF search is active.
    pub gif_pending: bool,
    pub gif_error: Option<GifError>,
    /// The key the last GIF request went out with, so one GIPHY rejected can
    /// be told from the key it was replaced with since.
    pub gif_key: Option<String>,
    /// The list the sticker tab shows.
    pub sticker_shelf: StickerShelf,
    /// Text in the sticker search field.
    pub sticker_search: String,
    /// Emojis each listed sticker is tagged with.
    pub sticker_emojis: std::collections::HashMap<PathBuf, Vec<String>>,
    /// Text in the "New pack" field.
    pub sticker_pack_name: String,
    /// The picture being made into a sticker.
    pub sticker_draft: Option<crate::model::StickerDraft>,
    /// The staged picture being cropped, while the cropper is open.
    pub picture_edit: Option<crate::model::PictureEdit>,
    /// The staged picture whose size was asked for, and whose cropper that
    /// answer may still open. A size that arrives for anything else has been
    /// overtaken by a cancellation or by another picture, and opening the
    /// cropper on it would take the window off whoever has it now.
    pub picture_inspecting: Option<AttachmentId>,
    /// A picture to open in the editor once its last edit is written, so two
    /// writes of one picture never race.
    pub picture_reopen: Option<AttachmentId>,
    /// Whether the cropper asked for follows focus: asked for from the keys
    /// or with a screen reader, as `ui::overlay::followed` says at the time
    /// of asking. A file opens the cropper only once its size is read, in a
    /// later frame that no longer knows how it was asked for.
    pub picture_edit_followed: Option<bool>,
    /// The pixels of a pasted picture being cropped again, keyed by the buffer
    /// they came from. Cropping a pasted picture leaves a file where the strip
    /// had the pixels, so the cropper has to draw from the buffer itself.
    pub picture_texture: Option<(usize, egui::TextureHandle)>,
    /// The open editor's marks, drawn as a texture.
    pub(crate) picture_marks: crate::ui::image_editor::MarksLayers,
    /// A pack shared in a chat, being viewed: the pack and its publisher.
    pub sticker_preview: Option<(StickerPack, String)>,
    /// Whether the viewed pack is still downloading.
    pub sticker_preview_pending: bool,
    /// The number of the last shared pack asked for, so an answer to an
    /// older question, or another window's, is not shown here.
    pub(super) sticker_preview_request: u64,
    /// The same for the picture picked for the sticker maker.
    pub(super) sticker_picture_request: u64,
    /// A pack just created here, selected once the backend lists it.
    pub(super) sticker_pack_created: Option<String>,
    /// The wheel step, and on Linux the touchpad's scale, glide and axis
    /// lock.
    pub(crate) scrolling: fastframe_scroll::Scrolling,
    /// Keeps a scroll gesture with the pane it began over.
    pub scroll_route: ScrollRoute,
    pub page: Page,
    pub dialog: Option<Dialog>,
    /// Places visited in this window, for the mouse's back and forward
    /// buttons. Cleared when the account on screen changes.
    pub(super) nav_history: History,
    /// Chat filter in the forwarding destination dialog.
    pub forward_search: String,
    /// Recipients chosen in the forwarding dialog, all chats of the account
    /// on screen, in the order they were picked.
    pub forward_recipients: Vec<ChatId>,
    /// Whether the forwarding dialog shows its recipients for confirmation.
    pub forward_reviewing: bool,
    /// How many recipients the forwarding dialog's messages may have.
    pub forward_limit: usize,
    /// The group name being typed in the group info dialog.
    pub group_name_edit: Option<String>,
    /// The group description being typed in the info panel.
    pub group_description_edit: Option<String>,
    /// The new-contact dialog's "Save to phone" box.
    pub new_contact_to_phone: bool,
    /// Name typed in the label manager.
    pub label_name: String,
    /// Colour the manager will use for the next label.
    pub label_color: String,
    /// Label being renamed, with the name being typed.
    pub label_editing: Option<(String, String)>,
    pub toasts: Vec<Toast>,
    /// Invalidates editor history when a composer closes and reopens before
    /// another frame, including a new session reusing the same account id.
    pub(super) composer_undo_epoch: u64,
    /// Text a link put in the composer, with the chat it belongs to. Text the
    /// reader never changed is not their draft, so a chat they leave does not
    /// store it in place of the one they wrote.
    pub(super) prefilled: Option<(ChatId, String)>,
    /// Whether to scroll the conversation to its newest message.
    pub scroll_to_bottom: bool,
    /// One-shot: an explicit jump (Ctrl+End, or the return-to-bottom button)
    /// must reach the bottom even while a message bubble retains keyboard
    /// focus, unlike `scroll_to_bottom` set for other reasons (opening a
    /// chat, sending a message), which still defers to that focus so it is
    /// not pulled out from under a keyboard-navigating reader.
    pub scroll_to_bottom_forced: bool,
    /// A pending page-relative scroll for the open chat, consumed by its
    /// message list on the next frame.
    pub scroll_page: Option<Scroll>,
    /// Whether the conversation was at the bottom last frame.
    pub at_bottom: bool,
    /// Where the open chat is being read, as of the last frame. egui has the
    /// scroll position, but only for as long as its window lives.
    pub(crate) reading_place: Option<ReadingPlace>,
    /// Message id to scroll into view.
    pub scroll_anchor: Option<String>,
    /// A message reached from a quote or a search result, which flashes
    /// once it is in view so the eye finds it.
    pub jump_highlight: Option<JumpHighlight>,
    /// The current message of each chat's message list, by id: where the
    /// arrows move from and what a screen reader reads. A chat without one
    /// starts on its newest message.
    pub message_cursor: HashMap<ChatId, String>,
    /// The newest message the keys took the list's cursor to, with its chat,
    /// at the true bottom. While the cursor stays on it, the list holds the
    /// view at the bottom as the return-to-bottom button does, so messages
    /// arriving after it are followed.
    pub cursor_followed: Option<(ChatId, String)>,
    /// One-shot: scroll the open chat's current message into view.
    pub reveal_cursor: bool,
    /// Whether the open chat's message list had keyboard focus in the last
    /// frame drawn. Actions cannot see egui focus, so the list records it.
    pub messages_focused: bool,
    /// One-shot: give the open chat's message list keyboard focus when it is
    /// next drawn.
    pub focus_messages: bool,
    /// A read-only chat's message list asked for focus in a pass that drew
    /// it hidden: the chat it was for, which a later visible pass of that
    /// chat honours, and no other chat.
    pub(crate) list_focus_deferred: Option<ChatId>,
    pub focus_composer: bool,
    pub window_focused: bool,
    /// Whether the chat on screen is only the one reopened at launch: nobody
    /// has pressed a key, clicked or scrolled here yet, nor asked for a chat.
    /// Until then its messages stay unread, so starting ZapFast (at login,
    /// say) never tells the other side they were read (#1520).
    pub(super) launch_untouched: bool,
    /// Spoken announcements for screen readers, emitted every frame.
    pub announcer: crate::announcer::Announcer,
    pub poll_draft: PollDraft,
    /// What the location dialog has to read, cleared when it opens.
    pub location_draft: String,
    pub contact_edit: Option<(String, String)>,
}

impl Window {
    /// Gives the egui plugins that serve every window what this one keeps
    /// for them.
    pub(super) fn attach(&self, ctx: &egui::Context) {
        crate::transcript::keep_rows(ctx, &self.copy_rows);
        crate::ui::conversation::keep_selection_view(ctx, &self.selection_view);
    }

    /// Drops what belonged to the egui context of a window that is gone. The
    /// pictures themselves stay, and a new window uploads them again.
    pub(super) fn detach(&mut self) {
        self.camera_texture = None;
        self.picture_texture = None;
        self.picture_marks = Default::default();
        for staged in &mut self.pending {
            staged.detach();
        }
        if let Some(preview) = &mut self.image_preview {
            preview.clear_prefetch();
        }
        self.paste_keys = PasteKeys::default();
        // A new window starts with nothing focused: a message list that had
        // focus in the last one does not hold it back from the composer.
        self.messages_focused = false;
        // It starts with nothing scrolled either.
        if let Some(place) = &mut self.reading_place {
            place.resume = true;
        }
    }

    /// A window on `open_chat`, with nothing typed or opened in it yet.
    pub(super) fn new(open_chat: Option<ChatId>) -> Self {
        Self {
            open_draft_priority: false,
            composer: String::new(),
            composer_mentions: Vec::new(),
            composer_preview: None,
            preview_typed_at: None,
            preview_seen: None,
            preview_staged: false,
            emoji_start: None,
            emoji_list_shown: false,
            emoji_selected: 0,
            mention_start: None,
            mention_selected: 0,
            reply_to: None,
            reply_when_loaded: None,
            editing: None,
            edit_draft: None,
            composing: false,
            last_keystroke: None,
            chat_search_open: false,
            info: None,
            info_media: None,
            info_media_pending: false,
            info_media_stale: false,
            info_textures: HashSet::new(),
            info_uris: Vec::new(),
            info_released: Vec::new(),
            info_media_request: 0,
            info_media_failed: false,
            info_members: None,
            info_member_search: String::new(),
            info_expanded: InfoExpanded::default(),
            info_invite: None,
            info_focus: None,
            chat_search: String::new(),
            chat_search_hits: Vec::new(),
            chat_search_truncated: false,
            chat_search_limit: crate::model::CHAT_SEARCH_PAGE,
            chat_search_request: 0,
            chat_search_pending: false,
            chat_search_selected: None,
            chat_search_day: None,
            chat_search_month: crate::util::today(),
            chat_search_calendar: false,
            focus_chat_search: false,
            chat_lock_entry: String::new(),
            chat_lock_confirm: String::new(),
            chat_lock_error: false,
            new_chat_search: String::new(),
            send_contact_search: String::new(),
            send_contact_picked: None,
            focus_send_contact: false,
            message_receipts: None,
            receipts_watch: None,
            invite: None,
            unread_divider: None,
            selection: None,
            selection_anchor: None,
            sweep: None,
            dropping: false,
            drop_pointer: None,
            drop_hover: None,
            drop_hover_seen: false,
            drop_opened_at: None,
            paste_keys: PasteKeys::default(),
            pending_paste: None,
            picker: None,
            picker_anchor: None,
            picker_search: String::new(),
            picker_recent: None,
            picker_focus: false,
            reaction_target: None,
            reaction_anchor: None,
            reaction_beside_menu: false,
            open_message_menu: None,
            reaction_from_list: false,
            #[cfg(any(test, feature = "demo"))]
            open_header_menu: None,
            #[cfg(any(test, feature = "demo"))]
            open_member_menu: None,
            #[cfg(any(test, feature = "demo"))]
            open_timer_menu: None,
            #[cfg(any(test, feature = "demo"))]
            open_selection_delete_menu: false,
            emoji_jump: None,
            pending: Vec::new(),
            pending_view_once: false,
            composer_tools_open: false,
            pending_follow: None,
            recording: None,
            camera: None,
            camera_chat: None,
            camera_texture: None,
            image_preview: None,
            motion_playing: None,
            sticker_view: None,
            viewer_media: Vec::new(),
            viewer_media_chat: None,
            viewer_media_state: HashMap::new(),
            copy_rows: Default::default(),
            selection_view: Default::default(),
            gif_query: String::new(),
            gif_results: Vec::new(),
            gif_next_offset: None,
            gif_request: 0,
            gif_requested: HashSet::new(),
            gif_pending: false,
            gif_error: None,
            gif_key: None,
            sticker_shelf: StickerShelf::default(),
            sticker_search: String::new(),
            sticker_emojis: std::collections::HashMap::new(),
            sticker_pack_name: String::new(),
            sticker_pack_created: None,
            sticker_preview: None,
            sticker_preview_pending: false,
            sticker_preview_request: 0,
            sticker_picture_request: 0,
            sticker_draft: None,
            picture_edit: None,
            picture_inspecting: None,
            picture_reopen: None,
            picture_edit_followed: None,
            picture_texture: None,
            picture_marks: Default::default(),
            scrolling: fastframe_scroll::Scrolling::default(),
            scroll_route: ScrollRoute::default(),
            page: Page::Chats,
            dialog: None,
            nav_history: History::default(),
            forward_search: String::new(),
            forward_recipients: Vec::new(),
            forward_reviewing: false,
            forward_limit: crate::model::FORWARD_LIMIT,
            group_name_edit: None,
            group_description_edit: None,
            new_contact_to_phone: true,
            label_name: String::new(),
            label_color: crate::archive::DEFAULT_COLOR.to_owned(),
            label_editing: None,
            toasts: Vec::new(),
            composer_undo_epoch: 0,
            prefilled: None,
            scroll_to_bottom: true,
            scroll_to_bottom_forced: false,
            scroll_page: None,
            at_bottom: true,
            reading_place: None,
            scroll_anchor: None,
            jump_highlight: None,
            message_cursor: HashMap::new(),
            cursor_followed: None,
            reveal_cursor: false,
            messages_focused: false,
            focus_messages: false,
            list_focus_deferred: None,
            focus_composer: false,
            window_focused: false,
            launch_untouched: open_chat.is_some(),
            announcer: Default::default(),
            poll_draft: PollDraft::default(),
            location_draft: String::new(),
            contact_edit: None,
            open_chat,
        }
    }
}
