//! Chats in windows of their own.
//!
//! The main window has the chat list, the pages, calls and settings, as it
//! always had. A chat's window shows one chat of one account, with its own
//! [`Window`] and its own egui data. One window at a time is in place:
//! `App::window` is what it shows, `App::active` the account it shows it from
//! and `App::actions` what was pressed in it. So what draws a window or
//! changes it is the same code for all of them, and
//! [`App::in_window`] puts another one in place for the length of a call.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::util::IdTypeMap;
use egui::{ViewportCommand, ViewportId};

use super::{App, Window};
use crate::backend::Event;
use crate::model::{AccountId, Action, ChatId, Dialog, Page};
use crate::theme::Palette;

mod policy;
mod root;

pub(super) use policy::WindowId;
use policy::{Fate, Owner, Place, Route, Standing};

/// The size a chat's window opens with, and its least, in points.
const SIZE: egui::Vec2 = egui::vec2(480.0, 720.0);
const MIN_SIZE: egui::Vec2 = egui::vec2(360.0, 300.0);

/// How long no window may have the focus before the account counts as left:
/// one window loses it before the next one is known to have it.
const FOCUS_MOVES: Duration = Duration::from_millis(150);

/// How long the desktop may still settle a new window's size, as nobody
/// resizes one that soon.
const SIZE_SETTLES: Duration = Duration::from_secs(1);

/// A window that shows one chat.
pub(super) struct ChatWindow {
    id: u64,
    /// The number in its viewport's id. A new number is a new window to the
    /// desktop, which is how one comes forward on Wayland.
    shown_as: u64,
    /// Whether it is drawn in eframe's window, in the main one's place:
    /// `Windows::root` is this one.
    in_root: bool,
    account: AccountId,
    /// What it shows; the main window's state while this one is in place.
    pub(super) window: Window,
    /// What egui keeps for the widgets of this window: `Context::data` while
    /// it is drawn.
    memory: IdTypeMap,
    /// The palette `memory` has fastframe's look in.
    look: Option<Palette>,
    title: String,
    /// The size it was made with, constant while it is open: egui resizes a
    /// window whose builder asks for another one.
    opened_size: egui::Vec2,
    /// The size it is made with the next time.
    size: egui::Vec2,
    /// The size it was last drawn in.
    drawn_size: egui::Vec2,
    /// When it was first drawn since it was last made.
    made: Option<Instant>,
    /// Whether it had the focus when it was last drawn.
    focused: bool,
    /// When it last got the focus.
    used: Option<Instant>,
    /// Whether it comes forward with its next frame.
    raise: bool,
    /// What it has yet to run; the main window's queue while it is in place.
    actions: Vec<Action>,
    /// Whether the reader closed it.
    closing: bool,
}

impl ChatWindow {
    fn viewport(&self) -> ViewportId {
        if self.in_root {
            ViewportId::ROOT
        } else {
            ViewportId::from_hash_of(("chat-window", self.shown_as))
        }
    }

    /// What the desktop makes the window from. `size` is in points, of which
    /// each takes `scale` of the desktop's.
    fn builder(&self, badge: &Badge, size: egui::Vec2, scale: f32) -> egui::ViewportBuilder {
        egui::ViewportBuilder::default()
            .with_title(self.title.clone())
            .with_app_id(badge.app_id.clone())
            .with_icon(badge.icon.clone())
            .with_inner_size(size * scale)
            .with_min_inner_size(MIN_SIZE * scale)
    }
}

/// The main window's account while a chat's window is in place.
struct MainPlace {
    active: usize,
    events_hidden: bool,
}

/// An action pressed in a chat's window that the main one runs.
struct Handed {
    account: AccountId,
    action: Action,
    /// Whether the main window comes forward to show it.
    forward: bool,
}

/// How every chat's window is announced to the desktop.
#[derive(Clone)]
struct Badge {
    app_id: String,
    icon: Arc<egui::IconData>,
}

impl Badge {
    fn new(demo: bool) -> Self {
        Self {
            app_id: if demo {
                "zapfast-demo".to_owned()
            } else {
                fastframe_desktop::desktop_entry("zapfast")
            },
            icon: Arc::new(crate::util::window_icon()),
        }
    }
}

/// The windows besides the main one.
#[derive(Default)]
pub(super) struct Windows {
    pub(super) chats: Vec<ChatWindow>,
    /// The window in place.
    current: WindowId,
    main: Option<MainPlace>,
    /// The window that eframe's was made for.
    root: WindowId,
    /// Whether the main window was closed, or hidden, and left the chats'.
    main_closed: bool,
    /// Whether the last chat's window to go was closed by the reader.
    dismissed: bool,
    /// The main window's account while another account's events or queued
    /// actions are being applied.
    pub(super) main_active: Option<usize>,
    handed: Vec<Handed>,
    /// The window the main one's last action was left to, for the one that
    /// goes with it: [`policy::follows`].
    pub(super) followed: Option<u64>,
    /// The window whose clip the one player plays.
    pub(super) sound: WindowId,
    /// The viewports of windows that are gone, whose animations the next
    /// frame frees.
    left: Vec<ViewportId>,
    /// When every window was found without the focus.
    unfocused: Option<Instant>,
    badge: Option<Badge>,
    /// The last number given to a window.
    last: u64,
}

impl Windows {
    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn chat(&self, id: u64) -> Option<&ChatWindow> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    fn chat_mut(&mut self, id: u64) -> Option<&mut ChatWindow> {
        self.chats.iter_mut().find(|chat| chat.id == id)
    }
}

/// What only the main window shows, out of the way while a chat's window is
/// drawn: the keys and the dialogs look at it.
struct MainOnly {
    show_update: bool,
    show_starred: bool,
    show_all_unread: bool,
    call_surface_hidden: bool,
    call_fullscreen: bool,
    search: String,
    focus_search: bool,
    locked_folder: bool,
    show_archived: bool,
    new_group: Option<crate::new_group::Draft>,
    picked_call: Option<(ChatId, String)>,
}

/// Which window is in place, and where things run.
impl App {
    /// Runs `run` with the window `target` in place, and puts back the one
    /// that was. `None` when that window, or its account, is gone.
    pub(super) fn in_window<R>(
        &mut self,
        target: WindowId,
        run: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        let from = self.windows.current;
        if from == target {
            return Some(run(self));
        }
        if let WindowId::Chat(id) = target {
            let account = &self.windows.chat(id)?.account;
            self.accounts.iter().find(|known| &known.id == account)?;
        }
        self.put_main_in_place();
        self.put_in_place(target);
        let answer = run(self);
        debug_assert_eq!(self.windows.current, target);
        self.put_main_in_place();
        self.put_in_place(from);
        Some(answer)
    }

    /// Puts a chat's window in the main one's place.
    fn put_in_place(&mut self, target: WindowId) {
        let WindowId::Chat(id) = target else {
            return;
        };
        let Some(chat) = self.windows.chat(id) else {
            return;
        };
        let Some(active) = self
            .accounts
            .iter()
            .position(|account| account.id == chat.account)
        else {
            return;
        };
        self.windows.main = Some(MainPlace {
            active: self.active,
            events_hidden: self.events_hidden,
        });
        self.windows.current = target;
        self.swap_with(id);
        self.active = active;
        self.events_hidden = false;
    }

    fn put_main_in_place(&mut self) {
        let WindowId::Chat(id) = self.windows.current else {
            return;
        };
        self.swap_with(id);
        self.windows.current = WindowId::Main;
        if let Some(main) = self.windows.main.take() {
            self.active = main.active;
            self.events_hidden = main.events_hidden;
        }
    }

    fn swap_with(&mut self, id: u64) {
        if let Some(chat) = self.windows.chats.iter_mut().find(|chat| chat.id == id) {
            std::mem::swap(&mut self.window, &mut chat.window);
            std::mem::swap(&mut self.actions, &mut chat.actions);
        }
    }

    /// Whether a chat's window is in place, not the main one.
    pub fn in_chat_window(&self) -> bool {
        self.windows.current != WindowId::Main
    }

    /// What leaves the open chat: a window that shows only that one closes.
    pub fn close_chat_action(&self) -> Action {
        if self.in_chat_window() {
            Action::CloseWindow
        } else {
            Action::CloseChat
        }
    }

    /// Whether the clip in the player belongs to the window in place.
    pub(super) fn owns_sound(&self) -> bool {
        self.windows.sound == self.windows.current
    }

    /// Gives the window in place the player.
    pub(super) fn take_sound(&mut self) {
        self.windows.sound = self.windows.current;
    }

    /// Runs `run` in the window whose clip plays.
    pub(super) fn in_sound_window(&mut self, run: impl FnOnce(&mut Self)) {
        if self.in_window(self.windows.sound, run).is_none() {
            self.windows.sound = WindowId::Main;
        }
    }

    /// Runs `run` in every window, the main one first.
    pub(super) fn in_every_window(&mut self, mut run: impl FnMut(&mut Self)) {
        self.in_window(WindowId::Main, &mut run);
        self.in_chat_windows(run);
    }

    pub(super) fn in_chat_windows(&mut self, mut run: impl FnMut(&mut Self)) {
        let chats: Vec<u64> = self.windows.chats.iter().map(|chat| chat.id).collect();
        for id in chats {
            self.in_window(WindowId::Chat(id), &mut run);
        }
    }

    /// Runs `run` in every window that shows the account in place: the main
    /// one, unless it shows another account, and its chats' own.
    pub(super) fn in_account_windows(&mut self, mut run: impl FnMut(&mut Self)) {
        let main = self.main_shows_account();
        if self.windows.chats.is_empty() {
            if main {
                run(self);
            }
            return;
        }
        let account = self.account().id.clone();
        let chats: Vec<u64> = self
            .windows
            .chats
            .iter()
            .filter(|chat| chat.account == account)
            .map(|chat| chat.id)
            .collect();
        if main {
            self.in_window(WindowId::Main, &mut run);
        }
        for id in chats {
            self.in_window(WindowId::Chat(id), &mut run);
        }
    }

    /// Changes every window that shows the account in place.
    pub(super) fn each_window(&mut self, mut change: impl FnMut(&mut Window)) {
        self.in_account_windows(|app| change(&mut app.window));
    }

    /// Every window's state, in no order: whichever is in place.
    pub(super) fn every_window(&self) -> impl Iterator<Item = &Window> {
        std::iter::once(&self.window).chain(self.windows.chats.iter().map(|chat| &chat.window))
    }

    pub(super) fn every_window_mut(&mut self) -> impl Iterator<Item = &mut Window> {
        std::iter::once(&mut self.window)
            .chain(self.windows.chats.iter_mut().map(|chat| &mut chat.window))
    }

    /// Every window but the one in place, whose slot holds the main one's.
    pub(super) fn other_windows_mut(&mut self) -> impl Iterator<Item = &mut Window> {
        self.windows.chats.iter_mut().map(|chat| &mut chat.window)
    }

    /// The account the main window shows, whichever is in place.
    pub(super) fn main_index(&self) -> usize {
        self.windows
            .main_active
            .or_else(|| self.windows.main.as_ref().map(|main| main.active))
            .unwrap_or(self.active)
    }

    /// Whether the main window shows the account in place.
    pub(super) fn main_shows_account(&self) -> bool {
        if self.in_chat_window() {
            self.main_index() == self.active
        } else {
            !self.events_hidden
        }
    }

    /// What `chat` shows, whichever window is in place.
    fn window_of<'a>(&'a self, chat: &'a ChatWindow) -> &'a Window {
        if self.windows.current == WindowId::Chat(chat.id) {
            &self.window
        } else {
            &chat.window
        }
    }

    /// What the main window shows, whichever window is in place.
    pub(super) fn main_window(&self) -> &Window {
        match self.windows.current {
            WindowId::Main => &self.window,
            WindowId::Chat(id) => self
                .windows
                .chat(id)
                .map_or(&self.window, |chat| &chat.window),
        }
    }

    /// The window that shows `chat` of `account`, besides the main one.
    pub(super) fn showing(&self, account: &AccountId, chat: &str) -> Option<u64> {
        self.windows
            .chats
            .iter()
            .find(|window| {
                &window.account == account
                    && self.window_of(window).open_chat.as_deref() == Some(chat)
            })
            .map(|window| window.id)
    }

    /// Whether `chat` of `account` is in a window of its own.
    pub fn shown_apart(&self, account: &AccountId, chat: &str) -> bool {
        self.showing(account, chat).is_some()
    }

    /// Whether `chat` of the account in place has a window of its own.
    pub fn has_own_window(&self, chat: &str) -> bool {
        self.shown_apart(&self.account().id, chat)
    }

    /// Runs `run` in the window that shows `chat` of the account in place.
    pub(super) fn in_window_of<R>(
        &mut self,
        chat: &str,
        run: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        if self.window.open_chat.as_deref() == Some(chat) {
            return Some(run(self));
        }
        let id = self.showing(&self.account().id, chat)?;
        self.in_window(WindowId::Chat(id), run)
    }

    /// Which of the account's windows takes `event`, by [`policy::owner`].
    pub(super) fn event_window(&self, event: &Event) -> WindowId {
        if self.windows.chats.is_empty() {
            return WindowId::Main;
        }
        let account = &self.account().id;
        let find = |matches: &dyn Fn(&ChatWindow) -> bool| {
            self.windows
                .chats
                .iter()
                .find(|chat| &chat.account == account && matches(chat))
                .map_or(WindowId::Main, |chat| WindowId::Chat(chat.id))
        };
        match policy::owner(event) {
            Owner::Main => WindowId::Main,
            Owner::Chat(chat) => find(&|window| window.window.open_chat.as_deref() == Some(chat)),
            Owner::Info(chat) => {
                let panel = find(&|window| {
                    window
                        .window
                        .info
                        .as_ref()
                        .is_some_and(|info| info.chat == chat)
                });
                if panel == WindowId::Main {
                    find(&|window| window.window.open_chat.as_deref() == Some(chat))
                } else {
                    panel
                }
            }
            Owner::Request(request) => find(&|window| {
                let window = &window.window;
                [
                    window.chat_search_request,
                    window.info_media_request,
                    window.gif_request,
                    window.sticker_preview_request,
                    window.sticker_picture_request,
                ]
                .contains(&request)
            }),
            Owner::Attachment(id) => {
                find(&|window| window.window.pending.iter().any(|staged| staged.id == id))
            }
            Owner::Invite(target) => find(&|window| {
                window
                    .window
                    .invite
                    .as_ref()
                    .is_some_and(|invite| &invite.target == target)
            }),
            Owner::Export => {
                find(&|window| matches!(window.window.dialog, Some(Dialog::ExportChat { .. })))
            }
            Owner::Front => find(&|window| window.focused),
        }
    }
}

/// Actions that belong to another window than the one they came from.
impl App {
    /// Hands `action` to the window that runs it, and answers what is left
    /// to run in the one in place.
    pub(super) fn routed(&mut self, action: Action) -> Option<Action> {
        if self.in_chat_window() {
            let forward = match policy::route(&action, self.window.open_chat.as_deref()) {
                Route::Here => return Some(action),
                Route::Nowhere => return None,
                Route::Main => true,
                Route::App => false,
            };
            self.dismiss_for(&action);
            let account = self.account().id.clone();
            self.windows.handed.push(Handed {
                account,
                action,
                forward,
            });
            return None;
        }
        if self.windows.chats.is_empty() || self.app_lock.is_locked() {
            return Some(action);
        }
        if let Some(id) = self.windows.followed.take()
            && policy::follows(&action)
            && let Some(chat) = self.windows.chat_mut(id)
        {
            chat.actions.push(action);
            return None;
        }
        let account = self.account().id.clone();
        self.leave_to_own_window(&account, action)
    }

    /// Leaves an action that brings a chat on screen to that chat's own
    /// window, which comes forward. Answers it back when there is none.
    pub(super) fn leave_to_own_window(
        &mut self,
        account: &AccountId,
        action: Action,
    ) -> Option<Action> {
        let Some(id) = policy::opens(&action)
            .and_then(|(named, chat)| self.showing(named.unwrap_or(account), chat))
        else {
            return Some(action);
        };
        self.dismiss_for(&action);
        let action = match action {
            Action::OpenUnreadIn { account, chat } => {
                // Kept in the list while it shows, read or not.
                if self.show_all_unread {
                    self.all_unread_kept.insert((account, chat.clone()));
                }
                Action::OpenChat(chat)
            }
            other => other,
        };
        if let Some(chat) = self.windows.chat_mut(id) {
            chat.actions.push(action);
        }
        self.windows.followed = Some(id);
        self.raise_chat_window(id);
        None
    }

    /// Closes the dialog a chat was picked in, though another window opens it.
    fn dismiss_for(&mut self, action: &Action) {
        if matches!(
            action,
            Action::StartChat {
                dismiss_dialog: true,
                ..
            }
        ) {
            self.window.dialog = None;
        }
    }

    /// Runs in the main window what the chats' windows handed to it.
    pub(super) fn run_handed(&mut self, ctx: &egui::Context) {
        for handed in std::mem::take(&mut self.windows.handed) {
            let Handed {
                account,
                action,
                forward,
            } = handed;
            if !forward {
                self.apply(action, ctx);
                continue;
            }
            // A chat with a window of its own opens there, and the main one
            // stays as it is.
            let Some(action) = self.leave_to_own_window(&account, action) else {
                continue;
            };
            self.switch_account(&account);
            self.apply(
                match action {
                    // Pressed in another window, it only ever opens them.
                    Action::ToggleSettings => Action::Open(Page::Settings),
                    other => other,
                },
                ctx,
            );
            self.apply(Action::ShowWindow, ctx);
        }
    }
}

/// Opening, raising and closing.
impl App {
    /// Whether a chat of the account in place can be shown in its own window:
    /// a locked chat stays in the main window's locked folder, and a
    /// community is no conversation.
    pub fn can_have_window(&self, chat: &str) -> bool {
        self.is_linked()
            && self
                .chat(chat)
                .is_some_and(|chat| !chat.locked && !self.is_community_parent(chat))
    }

    /// Opens `chat` in a window of its own, or brings the one it has forward.
    /// The main window leaves it: a chat is shown in one window at a time.
    pub(super) fn open_chat_window(&mut self, chat: ChatId) {
        let account = self.account().id.clone();
        let shown_by = self.showing(&account, &chat);
        match policy::place(shown_by, self.can_have_window(&chat)) {
            Place::Refuse => return,
            Place::Raise(id) => {
                self.raise_chat_window(id);
                return;
            }
            Place::Open => {}
        }
        // Its clip goes along and plays on.
        let sounds = self.owns_sound()
            && [
                self.voice_clip_chat.as_ref(),
                self.video_chat.as_ref(),
                self.voice_wanted.as_ref().map(|(wanted, _, _)| wanted),
                self.video_wanted.as_ref().map(|(wanted, _)| wanted),
            ]
            .contains(&Some(&chat));
        if self.window.open_chat.as_deref() == Some(chat.as_str()) {
            self.picked_call = None;
            self.close_open_chat();
        }
        let id = self.windows.number();
        self.windows.chats.push(ChatWindow {
            id,
            shown_as: id,
            in_root: false,
            account,
            window: Window::new(None),
            memory: IdTypeMap::default(),
            look: None,
            title: String::new(),
            opened_size: SIZE,
            size: SIZE,
            drawn_size: SIZE,
            made: None,
            focused: false,
            used: None,
            raise: true,
            actions: Vec::new(),
            closing: false,
        });
        self.in_window(WindowId::Chat(id), |app| app.open_chat(chat));
        if sounds {
            self.windows.sound = WindowId::Chat(id);
        }
        self.waker.wake();
    }

    /// Brings a chat's window forward, with the message field ready.
    pub(super) fn raise_chat_window(&mut self, id: u64) {
        let Some(chat) = self.windows.chat_mut(id) else {
            return;
        };
        chat.raise = true;
        self.in_window(WindowId::Chat(id), |app| app.window.focus_composer = true);
        self.waker.wake();
    }

    /// Closes the window in place once it is drawn. False in the main one,
    /// which has its own way to close.
    pub(super) fn close_this_window(&mut self) -> bool {
        let WindowId::Chat(id) = self.windows.current else {
            return false;
        };
        if let Some(chat) = self.windows.chat_mut(id) {
            chat.closing = true;
        }
        true
    }

    /// Closes the windows that were closed, and those whose chat or account
    /// went away.
    pub(super) fn settle_chat_windows(&mut self) {
        let chats: Vec<(u64, bool)> = self
            .windows
            .chats
            .iter()
            .map(|chat| (chat.id, chat.closing))
            .collect();
        for (id, closed) in chats {
            let standing = self
                .in_window(WindowId::Chat(id), |app| Standing {
                    closed,
                    linked: app.is_linked(),
                    can_show: app
                        .window
                        .open_chat
                        .as_deref()
                        .is_some_and(|chat| app.can_have_window(chat)),
                })
                .unwrap_or(Standing {
                    closed,
                    linked: false,
                    can_show: false,
                });
            let fate = policy::fate(standing);
            if fate != Fate::Stay {
                self.windows.dismissed = closed;
                self.close_chat_window(id, fate == Fate::Close);
            }
        }
    }

    /// Closes the windows of an account that is being removed.
    pub(super) fn close_windows_of(&mut self, account: &AccountId) {
        let gone: Vec<u64> = self
            .windows
            .chats
            .iter()
            .filter(|chat| &chat.account == account)
            .map(|chat| chat.id)
            .collect();
        for id in gone {
            self.windows.dismissed = false;
            self.close_chat_window(id, false);
        }
    }

    fn close_chat_window(&mut self, id: u64, keep_draft: bool) {
        self.in_window(WindowId::Chat(id), |app| {
            app.window.dialog = None;
            app.follow_receipts();
            if keep_draft {
                app.close_open_chat();
            } else if let Some(chat) = app.window.open_chat.clone() {
                app.stop_composing(&chat);
            }
            if app.owns_sound() {
                app.stop_sound();
            }
        });
        if self.windows.sound == WindowId::Chat(id) {
            self.windows.sound = WindowId::Main;
        }
        let Some(index) = self.windows.chats.iter().position(|chat| chat.id == id) else {
            return;
        };
        let gone = self.windows.chats.remove(index);
        self.windows.left.push(gone.viewport());
        // The main window frees the pictures its info panel held.
        self.window.info_released.extend(gone.window.info_released);
        self.window.info_released.extend(gone.window.info_textures);
        self.forget_unstaged_pictures();
        // The desktop's window goes with the next frame, which leaves it out.
        self.waker.wake();
    }
}

fn bring_forward(ctx: &egui::Context, viewport: ViewportId) {
    // Focus alone leaves a minimized window where it is on Windows.
    ctx.send_viewport_cmd_to(viewport, ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd_to(viewport, ViewportCommand::Focus);
}

/// Drawing.
impl App {
    /// Draws the chats' windows, inside the main window's frame and after its
    /// own view, then runs what they handed to it. Every pass of the main
    /// window draws all of them: egui drops a window one leaves out. `ui` is
    /// the main window's, for a chat in its place.
    pub(super) fn show_chat_windows(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        for viewport in std::mem::take(&mut self.windows.left) {
            crate::animation::release(ctx, crate::ui::picker::gif_animations_in(viewport));
        }
        if !self.windows.chats.is_empty() {
            self.settle_chat_windows();
            let chats: Vec<u64> = self.windows.chats.iter().map(|chat| chat.id).collect();
            for id in chats {
                self.show_chat_window(ui, id);
            }
            self.settle_chat_windows();
            self.run_handed(ctx);
            self.report_presence();
        }
        self.settle_root(ctx);
    }

    fn show_chat_window(&mut self, ui: &mut egui::Ui, id: u64) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let title = self
            .in_window(WindowId::Chat(id), |app| {
                if app.app_lock.is_locked() {
                    return None;
                }
                app.current_chat().map(|chat| app.chat_title(chat))
            })
            .flatten()
            .unwrap_or_else(|| "ZapFast".to_owned());
        let badge = self.window_badge();
        let (palette, wayland) = (self.palette, self.wayland);
        // A Wayland compositor ignores a window that asks for the focus, and
        // gives it to one that is new.
        let anew = wayland
            && self
                .windows
                .chat(id)
                .is_some_and(|chat| chat.raise && chat.made.is_some() && !chat.in_root);
        let anew = anew.then(|| self.windows.number());
        let Some(chat) = self.windows.chat_mut(id) else {
            return;
        };
        let raise = std::mem::take(&mut chat.raise);
        let first = chat.look.is_none();
        let new_look = chat.look != Some(palette);
        chat.look = Some(palette);
        if chat.in_root {
            chat.made.get_or_insert_with(Instant::now);
            if chat.title != title {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Title(title.clone()));
                chat.title = title;
            }
            // Nothing but this chat is ever drawn in this window, so what
            // egui keeps for it stays where it is.
            self.in_window(WindowId::Chat(id), |app| {
                if first {
                    app.window.attach(ctx);
                    crate::theme::keep_system_frame(ctx);
                }
                app.chat_window_ui(ui, id);
            });
            return;
        }
        if let Some(number) = anew {
            crate::animation::release(ctx, crate::ui::picker::gif_animations_in(chat.viewport()));
            chat.shown_as = number;
            chat.opened_size = chat.size;
            chat.made = None;
        }
        let made = chat.made.is_none();
        chat.made.get_or_insert_with(Instant::now);
        chat.title = title;
        let viewport = chat.viewport();
        let builder = chat.builder(&badge, chat.opened_size, 1.0);
        let mut memory = std::mem::take(&mut chat.memory);
        if raise && made {
            self.activate_next_window();
        }
        ctx.data_mut(|data| std::mem::swap(data, &mut memory));
        if new_look {
            crate::ui::look::install(ctx, &palette);
        }
        self.in_window(WindowId::Chat(id), |app| {
            if first {
                app.window.attach(ctx);
            }
            ctx.show_viewport_immediate(viewport, builder, |ui, _| app.chat_window_ui(ui, id));
        });
        ctx.data_mut(|data| std::mem::swap(data, &mut memory));
        if let Some(chat) = self.windows.chat_mut(id) {
            chat.memory = memory;
        }
        if raise && !wayland {
            bring_forward(ctx, viewport);
        }
    }

    /// Gives the window about to be made the token of the notification click
    /// that asked for it, if any.
    fn activate_next_window(&mut self) {
        let token = self.window_activation.take();
        #[cfg(all(target_os = "linux", not(test)))]
        if let Some(token) = token {
            crate::notify::hand_to_next_window(token);
        }
        #[cfg(not(all(target_os = "linux", not(test))))]
        drop(token);
    }

    /// Brings forward the windows a notification or another launch asked
    /// for, before anything is drawn: while all of them are minimized,
    /// nothing is.
    pub(super) fn raise_shown_windows(&mut self, ctx: &egui::Context) {
        if self.wayland {
            self.raise_root_chat(ctx);
            return;
        }
        for chat in &mut self.windows.chats {
            if chat.made.is_some() && std::mem::take(&mut chat.raise) {
                // Only a window that is made can use it.
                self.window_activation.take();
                bring_forward(ctx, chat.viewport());
            }
        }
    }

    /// One pass of a chat's window, which is in place.
    fn chat_window_ui(&mut self, ui: &mut egui::Ui, id: u64) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        // What it was asked for since: a notification's message, say.
        self.apply_actions(ctx);
        self.end_pending_follow(ctx);
        let frame = self.begin_window(ui);
        let main_only = self.put_main_only_aside();
        crate::ui::show_chat_window(self, ui);
        self.bring_main_only_back(main_only);
        self.apply_actions(ctx);
        self.end_window(ctx, frame);
        let size = ctx.content_rect().size();
        if let Some(chat) = self.windows.chat_mut(id) {
            let settled = chat
                .made
                .is_some_and(|made| made.elapsed() >= SIZE_SETTLES);
            let last = std::mem::replace(&mut chat.drawn_size, size);
            chat.size = policy::next_size(chat.size, last, size, settled);
        }
    }

    /// Leaves what was picked in macOS's menu bar to the window that has the
    /// keyboard, as its shortcuts are pressed there.
    #[cfg(target_os = "macos")]
    pub(super) fn run_menu(&mut self) {
        let hidden = self.hidden();
        match self.windows.chats.iter_mut().find(|chat| chat.focused) {
            Some(chat) => chat.actions.extend(crate::macos::drain(false)),
            None => self.actions.extend(crate::macos::drain(hidden)),
        }
    }

    fn window_badge(&mut self) -> Badge {
        let demo = self.backend.is_offline();
        self.windows
            .badge
            .get_or_insert_with(|| Badge::new(demo))
            .clone()
    }

    fn put_main_only_aside(&mut self) -> MainOnly {
        use std::mem::{replace, take};
        MainOnly {
            show_update: take(&mut self.show_update),
            show_starred: take(&mut self.show_starred),
            show_all_unread: take(&mut self.show_all_unread),
            // The call's screen is in the main window, and leaves the keys
            // of this one alone.
            call_surface_hidden: replace(&mut self.call_surface_hidden, true),
            call_fullscreen: take(&mut self.call_fullscreen),
            search: take(&mut self.search),
            focus_search: take(&mut self.focus_search),
            locked_folder: take(&mut self.locked_folder),
            show_archived: take(&mut self.show_archived),
            new_group: self.new_group.take(),
            picked_call: self.picked_call.take(),
        }
    }

    fn bring_main_only_back(&mut self, aside: MainOnly) {
        self.show_update = aside.show_update;
        self.show_starred = aside.show_starred;
        self.show_all_unread = aside.show_all_unread;
        self.call_surface_hidden = aside.call_surface_hidden;
        self.call_fullscreen = aside.call_fullscreen;
        self.search = aside.search;
        self.focus_search = aside.focus_search;
        self.locked_folder = aside.locked_folder;
        self.show_archived = aside.show_archived;
        self.new_group = aside.new_group;
        self.picked_call = aside.picked_call;
    }

    /// Readies every chat's window for a new egui context: what the last one
    /// kept, its textures included, went with it.
    pub(super) fn detach_chat_windows(&mut self) {
        for chat in &mut self.windows.chats {
            chat.window.detach();
            chat.memory = IdTypeMap::default();
            chat.look = None;
            chat.made = None;
            // A new window gets the focus anew, and gives it to the message
            // field.
            chat.focused = false;
            chat.window.window_focused = false;
            chat.opened_size = chat.size;
        }
    }
}

/// Who is looking.
impl App {
    /// Follows the focus of the window in place, as its own frame reports it.
    pub(super) fn note_focus(&mut self, focused: bool) {
        self.window.window_focused = focused;
        if let WindowId::Chat(id) = self.windows.current
            && let Some(chat) = self.windows.chat_mut(id)
        {
            if focused && !chat.focused {
                chat.used = Some(Instant::now());
            }
            chat.focused = focused;
        }
    }

    /// Takes the focus from the chats' windows that lost it since they were
    /// drawn, before this frame's events: a message that comes in now was not
    /// read there. `away` is for all of them: hidden, or behind the lock.
    pub(super) fn drop_lost_focus(&mut self, ctx: &egui::Context, away: bool) {
        if self.windows.chats.is_empty() {
            return;
        }
        let lost: Vec<u64> = ctx.input(|input| {
            self.windows
                .chats
                .iter()
                .filter(|chat| {
                    away || input
                        .raw
                        .viewports
                        .get(&chat.viewport())
                        .is_some_and(|info| info.focused == Some(false))
                })
                .map(|chat| chat.id)
                .collect()
        });
        for id in lost {
            self.in_window(WindowId::Chat(id), |app| app.note_focus(false));
        }
    }

    /// The accounts whose chats someone is looking at, by index.
    pub(super) fn accounts_in_view(&self) -> Vec<usize> {
        let mut seen = Vec::new();
        if self.main_window().window_focused {
            seen.push(self.main_index());
        }
        for chat in self.windows.chats.iter().filter(|chat| chat.focused) {
            if let Some(index) = self
                .accounts
                .iter()
                .position(|account| account.id == chat.account)
            {
                seen.push(index);
            }
        }
        seen
    }

    /// Whether nobody looking may only mean that the focus is on its way
    /// from one window to another.
    pub(super) fn focus_may_move(&mut self, nobody: bool) -> bool {
        if !nobody || self.windows.chats.is_empty() {
            self.windows.unfocused = None;
            return false;
        }
        let since = *self.windows.unfocused.get_or_insert_with(Instant::now);
        let left = FOCUS_MOVES.saturating_sub(since.elapsed());
        if left.is_zero() {
            return false;
        }
        self.waker.wake_after(left);
        true
    }

    /// The chat of each account that its worker loads first: the one on
    /// screen, the main window's before the others' unless it is closed.
    pub(super) fn chat_in_view(&self, index: usize) -> Option<ChatId> {
        let account = &self.accounts[index].id;
        let main = || {
            (index == self.main_index())
                .then(|| self.main_window().open_chat.clone())
                .flatten()
        };
        let apart = || {
            let mut own = self
                .windows
                .chats
                .iter()
                .filter(|chat| &chat.account == account);
            own.clone()
                .find(|chat| chat.focused)
                .or_else(|| own.next())
                .and_then(|chat| self.window_of(chat).open_chat.clone())
        };
        if self.windows.main_closed {
            apart().or_else(main)
        } else {
            main().or_else(apart)
        }
    }

    /// The message whose receipts another window of the account follows.
    pub(super) fn other_receipts_watch(&self) -> Option<(ChatId, String)> {
        let account = &self.account().id;
        let main = (self.in_chat_window() && self.main_shows_account())
            .then(|| self.main_window().receipts_watch.clone())
            .flatten();
        main.or_else(|| {
            self.windows
                .chats
                .iter()
                .filter(|chat| {
                    &chat.account == account && self.windows.current != WindowId::Chat(chat.id)
                })
                .find_map(|chat| chat.window.receipts_watch.clone())
        })
    }
}

#[cfg(test)]
mod tests;
