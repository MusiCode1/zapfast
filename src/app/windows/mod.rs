//! Extra windows: a chat, or another account, in a window of its own.
//!
//! Upstream plans multiple windows (#578). Until it has them, this edition
//! adds them in modules of its own, entered from one-line hooks, so merging
//! upstream stays easy: [`policy`] decides, purely; [`labels`] words the
//! menu items; [`shell`] runs the windows.
//!
//! The hooks: `logic` and `ui` in the binary's frame, `close_all` before it
//! saves on quitting, `chat_menu` in the chat row's menu and `account_menu`
//! in the account switcher.

mod labels;
mod policy;
mod shell;

pub(crate) use shell::{account_menu, chat_menu};
pub use shell::{close_all, logic, ui};
