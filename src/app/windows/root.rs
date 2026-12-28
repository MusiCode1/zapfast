//! The window eframe runs on: closing the main one, and bringing it back.
//!
//! Every other window belongs to eframe's and goes when it does. It is the
//! main window's, so while chats are open in windows of their own, closing the
//! main one only hides it. Wayland cannot hide a window: there every window is
//! made again, and a chat is drawn in the main one's place.

use egui::{UserAttentionType, ViewportCommand, ViewportId};

use super::policy::{self, Desktop, Left, MainIs, Root, Showing};
use super::{App, Badge, ChatWindow, WindowId, bring_forward};
use crate::calls::CallPhase;
use crate::model::Action;

fn close_root(ctx: &egui::Context) {
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
}

/// Where the main window is.
impl App {
    fn desktop(&self) -> Desktop {
        Desktop {
            hides: !self.wayland,
            stays: self.keeps_running_on_close(),
        }
    }

    /// Whether the window in place is not on screen: there is none, or it is
    /// the main one, which was closed while chats have windows of their own.
    pub fn hidden(&self) -> bool {
        self.window_hidden || (self.windows.main_closed && !self.in_chat_window())
    }

    /// Whether eframe's window is the main one, and open. Its size and place
    /// are the ones to remember.
    pub(crate) fn main_in_root(&self) -> bool {
        self.windows.root == WindowId::Main && !self.windows.main_closed
    }

    /// Whether this frame draws the main window. One that is about to be
    /// replaced keeps its picture until it is gone.
    pub(crate) fn draws_main(&self) -> bool {
        self.windows.root == WindowId::Main && (self.reopen || !self.windows.main_closed)
    }

    /// The chat that takes the main window's place in the next one made: the
    /// one that is to come forward, or the last to have had the focus.
    fn next_root(&self) -> Option<&ChatWindow> {
        if !self.windows.main_closed || self.desktop().hides {
            return None;
        }
        let chats = &self.windows.chats;
        chats
            .iter()
            .find(|chat| chat.raise)
            .or_else(|| chats.iter().max_by_key(|chat| chat.used))
    }

    /// How to make the next window, when a chat takes the main one's place.
    pub fn chat_in_next_window(&self) -> Option<egui::ViewportBuilder> {
        let chat = self.next_root()?;
        // eframe makes its window before the zoom is set.
        Some(chat.builder(
            &Badge::new(self.backend.is_offline()),
            chat.size,
            self.settings.zoom,
        ))
    }

    /// Settles which window the one eframe just made is.
    pub(crate) fn attach_root(&mut self) {
        let next = self
            .next_root()
            .map_or(WindowId::Main, |chat| WindowId::Chat(chat.id));
        self.windows.root = next;
        self.windows.main_closed = next != WindowId::Main;
        for chat in &mut self.windows.chats {
            chat.in_root = WindowId::Chat(chat.id) == next;
        }
        if self.windows.main_closed {
            self.window.window_focused = false;
        }
    }

    /// Has every window made again, at once.
    fn rebuild(&mut self, ctx: &egui::Context) {
        self.reopen = true;
        close_root(ctx);
    }
}

/// Closing.
impl App {
    /// Closes the windows the desktop was asked to close. Seen here, and not
    /// as each is drawn: while all of them are minimized, none is.
    pub(crate) fn close_asked_windows(&mut self, ctx: &egui::Context) {
        // Closed by ZapFast itself, which settled then what follows.
        let settled = self.quit_requested || self.reopen || self.hide_intent;
        let asked: Vec<ViewportId> = ctx.input(|input| {
            input
                .raw
                .viewports
                .iter()
                .filter(|(id, info)| {
                    info.close_requested() && !(settled && **id == ViewportId::ROOT)
                })
                .map(|(id, _)| *id)
                .collect()
        });
        if asked.is_empty() {
            return;
        }
        let main = self.windows.root == WindowId::Main && asked.contains(&ViewportId::ROOT);
        for chat in &mut self.windows.chats {
            chat.closing |= asked.contains(&chat.viewport());
        }
        self.settle_chat_windows();
        if main {
            self.close_main_window(ctx, self.desktop().stays);
        }
        self.settle_root(ctx);
    }

    /// Closes the main window, or hides it to the tray. The chats' windows
    /// stay open without it. `stays` is whether ZapFast would run on without
    /// any.
    pub(crate) fn close_main_window(&mut self, ctx: &egui::Context, stays: bool) {
        let others = !self.windows.chats.is_empty();
        let desktop = Desktop {
            stays,
            ..self.desktop()
        };
        let root = policy::main_closes(others, desktop);
        match root {
            Root::Hide | Root::Rebuild => {
                let talking = self
                    .call
                    .as_ref()
                    .is_some_and(|call| call.phase.is_live() && call.phase != CallPhase::Incoming);
                if talking && !stays {
                    // It ends with the main window, as it does when that is
                    // the only one: nothing else shows the microphone is on.
                    self.apply(Action::HangupCall, ctx);
                }
                self.leave_main_window();
                self.windows.main_closed = true;
                if root == Root::Hide {
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
                } else {
                    self.rebuild(ctx);
                }
            }
            Root::Leave => {
                self.hide_intent = true;
                close_root(ctx);
            }
            Root::Keep | Root::Show | Root::Quit => {}
        }
    }

    /// Puts away what the main window shows only while someone sees it.
    pub(crate) fn leave_main_window(&mut self) {
        self.flush_open_draft();
        self.note_focus(false);
        self.clear_chat_lock_entry();
        if self.window.dialog == Some(crate::model::Dialog::UnlockLockedChats) {
            self.window.dialog = None;
        }
        if self.locked_folder || self.secret_code_matched() {
            self.close_locked_folder();
            self.search.clear();
            self.search_hits.clear();
        }
        // The window goes with the full screen it was in; a new one starts
        // at its normal size.
        self.call_fullscreen = false;
    }

    /// Does what follows once a chat's window is gone while the main one is
    /// closed.
    pub(super) fn settle_root(&mut self, ctx: &egui::Context) {
        if !self.windows.main_closed || self.quit_requested || self.reopen || self.hide_intent {
            return;
        }
        let left = Left {
            any: !self.windows.chats.is_empty(),
            in_place: self.windows.chats.iter().any(|chat| chat.in_root),
            dismissed: self.windows.dismissed,
        };
        match policy::chat_closes(left, self.desktop()) {
            Root::Keep | Root::Hide => {}
            Root::Rebuild => self.rebuild(ctx),
            Root::Leave => {
                self.hide_intent = true;
                close_root(ctx);
            }
            Root::Quit => self.apply(Action::Quit, ctx),
            Root::Show => self.show_main_window(ctx),
        }
    }
}

/// Coming forward.
impl App {
    /// Brings the main window forward, or back.
    pub(crate) fn show_main_window(&mut self, ctx: &egui::Context) {
        let main = if self.window_hidden {
            MainIs::Gone
        } else if self.windows.main_closed {
            MainIs::Closed
        } else {
            MainIs::Open
        };
        self.windows.main_closed = false;
        // A window that is being made comes forward by itself.
        if !self.reopen {
            self.show_root(ctx, main, !self.windows.chats.is_empty());
        }
    }

    /// Brings forward the chat drawn in the main window's place. A chat in a
    /// window of its own gets a new one for it, but eframe's is not made
    /// again alone, so this one comes forward as the main window does.
    pub(super) fn raise_root_chat(&mut self, ctx: &egui::Context) {
        if self.reopen {
            return;
        }
        let others = self.windows.chats.len() > 1;
        let asked = self
            .windows
            .chats
            .iter_mut()
            .find(|chat| chat.in_root && chat.made.is_some())
            .is_some_and(|chat| std::mem::take(&mut chat.raise));
        if asked {
            self.show_root(ctx, MainIs::Open, others);
        }
    }

    fn show_root(&mut self, ctx: &egui::Context, root: MainIs, others: bool) {
        if root == MainIs::Open && self.wayland && self.raise_on_compositor() {
            // The compositor (niri) focused the existing window and switched
            // to its workspace, so nothing is reopened.
            self.window_activation.take();
            return;
        }
        let showing = policy::root_shows(root, others, self.desktop().hides);
        // A clicked notification's token goes to the window made for it
        // (`take_window_activation`). An open window cannot use one (winit
        // cannot activate an existing window with a token), so it is dropped
        // where no window is made.
        if !matches!(showing, Showing::Make | Showing::Rebuild) {
            self.window_activation.take();
        }
        match showing {
            // The headless loop in `main` will create the window.
            Showing::Make => self.wants_show = true,
            // Wayland drops a programmatic focus or unminimize request, so a
            // minimized or covered window cannot come forward that way. Close
            // it and let the shell open a fresh one at once: the compositor
            // raises a new toplevel, and a notification click lands on a
            // visible window.
            Showing::Rebuild => self.rebuild(ctx),
            Showing::Ask => ctx.send_viewport_cmd_to(
                ViewportId::ROOT,
                ViewportCommand::RequestUserAttention(UserAttentionType::Informational),
            ),
            Showing::Unhide | Showing::Raise => {
                if showing == Showing::Unhide {
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
                }
                if cfg!(windows) {
                    // winit's Windows focus presses and releases a synthetic
                    // Alt, which arrives as Right Alt and toggles any global
                    // hotkey bound to it (a voice chat's mute key). The shell
                    // restores and raises the window through Win32 instead,
                    // and falls back to egui's focus only if Windows refuses.
                    self.raise_window = true;
                    ctx.request_repaint();
                } else {
                    bring_forward(ctx, ViewportId::ROOT);
                }
            }
        }
    }
}
