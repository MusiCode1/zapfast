//! Extra windows: a chat, or another account, in a window of its own.
//!
//! Upstream plans multiple windows (#578). Until it has them, this edition
//! adds them in modules of its own, entered from one-line hooks, so merging
//! upstream stays easy. Six modules decide, purely: [`policy`] which
//! window opens, closes or comes forward, [`actions`] where an action taken
//! in a window is carried out, [`events`] which window an account's event
//! answers, [`pictures`] which window remembers what about a staged
//! picture, [`prefs`] which settings a window keeps for itself, and
//! [`presence`] when an account's worker hears that someone looks at it.
//! [`labels`] words what the windows say, and [`shell`] runs the windows.
//!
//! The hooks: `ui` in the binary's frame and `close_all` before it saves on
//! quitting; `chat_menu` in the chat row's menu and `account_menu` in the
//! account switcher; and in `App`, `claim` as an event is applied,
//! `redirect` as an action is, `elsewhere` as a chat opens, `restoring` as
//! the main window turns to an account and `locking` as it locks.

mod actions;
mod events;
mod labels;
mod pictures;
mod policy;
mod prefs;
mod presence;
mod shell;

pub(crate) use shell::{account_menu, chat_menu, claim, elsewhere, locking, redirect, restoring};
pub use shell::{close_all, ui};
