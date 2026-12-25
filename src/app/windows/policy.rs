//! Which extra windows to open, bring forward or close. Pure: it reads what
//! the main window and the extra windows show, and returns decisions for
//! [`super::shell`] to carry out.

use crate::model::{AccountId, ChatId};

/// One extra window, for the life of the process.
pub type WindowId = u64;

/// What an extra window was opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One chat, in a window narrow enough to show the conversation alone.
    Chat,
    /// A whole account, chat list and all, beside the one the main window
    /// shows.
    Account,
}

/// Asked for from a menu, or by a window that opened a chat shown elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Chat {
        account: AccountId,
        chat: ChatId,
    },
    Account(AccountId),
    /// Bring forward the window that shows a chat.
    Focus(Holder),
}

/// What the main window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Main {
    pub accounts: Vec<AccountId>,
    pub active: Option<AccountId>,
    pub open_chat: Option<ChatId>,
    /// Behind the app lock or put away in the tray: nobody reads there, and
    /// the lock covers every window.
    pub away: bool,
}

/// One extra window as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub id: WindowId,
    pub kind: Kind,
    pub account: AccountId,
    /// The chat on screen, which the reader may have changed since.
    pub chat: Option<ChatId>,
}

/// Where a chat on screen is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Main,
    Window(WindowId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A new window. `take_from` closes the chat where it is open first:
    /// each window has a composer of its own, and two composers on one chat
    /// would each keep a different draft.
    Open {
        kind: Kind,
        account: AccountId,
        chat: Option<ChatId>,
        take_from: Option<Holder>,
    },
    Focus(WindowId),
    FocusMain,
    Ignore,
}

/// A chat on screen, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub holder: Holder,
    pub account: AccountId,
    pub chat: ChatId,
}

/// The size a new window opens at, in points.
pub fn size(kind: Kind) -> [f32; 2] {
    match kind {
        // Under the conversation-only width, so it shows no chat list.
        Kind::Chat => [480.0, 720.0],
        Kind::Account => [1000.0, 720.0],
    }
}

pub fn decide(request: &Request, main: &Main, windows: &[Window]) -> Decision {
    if main.away {
        return Decision::Ignore;
    }
    match request {
        Request::Chat { account, chat } => {
            if !main.accounts.contains(account) {
                return Decision::Ignore;
            }
            let shows =
                |window: &&Window| &window.account == account && window.chat.as_ref() == Some(chat);
            if let Some(window) = windows
                .iter()
                .filter(shows)
                .find(|window| window.kind == Kind::Chat)
            {
                return Decision::Focus(window.id);
            }
            let take_from =
                if main.active.as_ref() == Some(account) && main.open_chat.as_ref() == Some(chat) {
                    Some(Holder::Main)
                } else {
                    windows
                        .iter()
                        .find(shows)
                        .map(|window| Holder::Window(window.id))
                };
            Decision::Open {
                kind: Kind::Chat,
                account: account.clone(),
                chat: Some(chat.clone()),
                take_from,
            }
        }
        Request::Focus(Holder::Main) => Decision::FocusMain,
        Request::Focus(Holder::Window(id)) => {
            if windows.iter().any(|window| window.id == *id) {
                Decision::Focus(*id)
            } else {
                Decision::Ignore
            }
        }
        Request::Account(account) => {
            if !main.accounts.contains(account) || main.active.as_ref() == Some(account) {
                return Decision::Ignore;
            }
            match windows
                .iter()
                .find(|window| window.kind == Kind::Account && &window.account == account)
            {
                Some(window) => Decision::Focus(window.id),
                None => Decision::Open {
                    kind: Kind::Account,
                    account: account.clone(),
                    chat: None,
                    take_from: None,
                },
            }
        }
    }
}

/// Where else than `me` the chat is on screen. A chat is open in one
/// window at a time, since each window keeps its own composer for it:
/// opening it in a second one brings the first forward instead.
pub fn holder(held: &[Held], me: Holder, account: &AccountId, chat: &str) -> Option<Holder> {
    held.iter()
        .find(|held| held.holder != me && &held.account == account && held.chat == chat)
        .map(|held| held.holder)
}

/// The windows to close now, in the order given.
///
/// A window goes when its account is gone, when the main window is away,
/// when the main window turns to the account it shows whole, and when a
/// chat it shows is opened elsewhere: in the main window, or in a window
/// before it in `windows`.
pub fn stale(main: &Main, windows: &[Window]) -> Vec<WindowId> {
    windows
        .iter()
        .enumerate()
        .filter(|(index, window)| {
            let on_main = main.active.as_ref() == Some(&window.account);
            let same_chat = |chat: &Option<ChatId>| window.chat.is_some() && &window.chat == chat;
            main.away
                || !main.accounts.contains(&window.account)
                || (window.kind == Kind::Account && on_main)
                || (on_main && same_chat(&main.open_chat))
                || windows[..*index]
                    .iter()
                    .any(|earlier| earlier.account == window.account && same_chat(&earlier.chat))
        })
        .map(|(_, window)| window.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> AccountId {
        AccountId(value.to_owned())
    }

    fn screen() -> Main {
        Main {
            accounts: vec![id("1"), id("2")],
            active: Some(id("1")),
            open_chat: Some("ada".to_owned()),
            away: false,
        }
    }

    fn window(id_: WindowId, kind: Kind, account: &str, chat: Option<&str>) -> Window {
        Window {
            id: id_,
            kind,
            account: id(account),
            chat: chat.map(str::to_owned),
        }
    }

    fn chat(account: &str, chat: &str) -> Request {
        Request::Chat {
            account: id(account),
            chat: chat.to_owned(),
        }
    }

    #[test]
    fn a_chat_open_in_the_main_window_moves_to_the_new_one() {
        assert_eq!(
            decide(&chat("1", "ada"), &screen(), &[]),
            Decision::Open {
                kind: Kind::Chat,
                account: id("1"),
                chat: Some("ada".to_owned()),
                take_from: Some(Holder::Main),
            }
        );
    }

    #[test]
    fn another_chat_opens_without_touching_the_main_window() {
        assert_eq!(
            decide(&chat("1", "bob"), &screen(), &[]),
            Decision::Open {
                kind: Kind::Chat,
                account: id("1"),
                chat: Some("bob".to_owned()),
                take_from: None,
            }
        );
    }

    #[test]
    fn the_same_chat_id_on_another_account_is_another_chat() {
        let decision = decide(&chat("2", "ada"), &screen(), &[]);
        assert!(matches!(
            decision,
            Decision::Open {
                take_from: None,
                ..
            }
        ));
    }

    #[test]
    fn a_chat_with_a_window_of_its_own_brings_it_forward() {
        let windows = [window(4, Kind::Chat, "1", Some("bob"))];
        assert_eq!(
            decide(&chat("1", "bob"), &screen(), &windows),
            Decision::Focus(4)
        );
    }

    #[test]
    fn a_chat_open_in_an_account_window_moves_out_of_it() {
        let windows = [window(4, Kind::Account, "2", Some("bob"))];
        assert_eq!(
            decide(&chat("2", "bob"), &screen(), &windows),
            Decision::Open {
                kind: Kind::Chat,
                account: id("2"),
                chat: Some("bob".to_owned()),
                take_from: Some(Holder::Window(4)),
            }
        );
    }

    #[test]
    fn an_account_opens_once() {
        assert_eq!(
            decide(&Request::Account(id("2")), &screen(), &[]),
            Decision::Open {
                kind: Kind::Account,
                account: id("2"),
                chat: None,
                take_from: None,
            }
        );
        let windows = [window(7, Kind::Account, "2", None)];
        assert_eq!(
            decide(&Request::Account(id("2")), &screen(), &windows),
            Decision::Focus(7)
        );
    }

    #[test]
    fn the_account_on_the_main_window_and_unknown_ones_open_nothing() {
        assert_eq!(
            decide(&Request::Account(id("1")), &screen(), &[]),
            Decision::Ignore
        );
        assert_eq!(
            decide(&Request::Account(id("9")), &screen(), &[]),
            Decision::Ignore
        );
        assert_eq!(decide(&chat("9", "ada"), &screen(), &[]), Decision::Ignore);
    }

    #[test]
    fn nothing_opens_while_the_main_window_is_away() {
        let away = Main {
            away: true,
            ..screen()
        };
        assert_eq!(decide(&chat("1", "bob"), &away, &[]), Decision::Ignore);
    }

    #[test]
    fn every_window_closes_while_the_main_window_is_away() {
        let away = Main {
            away: true,
            ..screen()
        };
        let windows = [
            window(1, Kind::Chat, "1", Some("bob")),
            window(2, Kind::Account, "2", None),
        ];
        assert_eq!(stale(&away, &windows), vec![1, 2]);
    }

    #[test]
    fn a_window_closes_when_its_account_is_gone() {
        let windows = [window(1, Kind::Chat, "3", Some("bob"))];
        assert_eq!(stale(&screen(), &windows), vec![1]);
    }

    #[test]
    fn an_account_window_closes_when_the_main_window_turns_to_its_account() {
        let windows = [window(1, Kind::Account, "1", None)];
        assert_eq!(stale(&screen(), &windows), vec![1]);
        let windows = [window(1, Kind::Account, "2", None)];
        assert!(stale(&screen(), &windows).is_empty());
    }

    #[test]
    fn a_chat_window_closes_when_the_main_window_opens_its_chat() {
        let windows = [
            window(1, Kind::Chat, "1", Some("ada")),
            window(2, Kind::Chat, "1", Some("bob")),
            window(3, Kind::Chat, "2", Some("ada")),
        ];
        assert_eq!(stale(&screen(), &windows), vec![1]);
    }

    #[test]
    fn the_later_of_two_windows_on_one_chat_closes() {
        let windows = [
            window(1, Kind::Account, "2", Some("bob")),
            window(2, Kind::Chat, "2", Some("bob")),
        ];
        assert_eq!(stale(&screen(), &windows), vec![2]);
    }

    #[test]
    fn windows_with_no_chat_open_never_clash() {
        let windows = [
            window(1, Kind::Chat, "1", None),
            window(2, Kind::Chat, "1", None),
        ];
        let no_chat = Main {
            open_chat: None,
            ..screen()
        };
        assert!(stale(&no_chat, &windows).is_empty());
    }

    #[test]
    fn a_chat_shown_elsewhere_is_found_there_and_not_here() {
        let held = [
            Held {
                holder: Holder::Main,
                account: id("1"),
                chat: "ada".to_owned(),
            },
            Held {
                holder: Holder::Window(3),
                account: id("1"),
                chat: "bob".to_owned(),
            },
        ];
        assert_eq!(
            holder(&held, Holder::Window(3), &id("1"), "ada"),
            Some(Holder::Main)
        );
        assert_eq!(
            holder(&held, Holder::Main, &id("1"), "bob"),
            Some(Holder::Window(3))
        );
        assert_eq!(holder(&held, Holder::Main, &id("1"), "ada"), None);
        assert_eq!(holder(&held, Holder::Window(3), &id("1"), "bob"), None);
        assert_eq!(holder(&held, Holder::Window(3), &id("2"), "ada"), None);
    }

    #[test]
    fn bringing_a_window_forward() {
        let windows = [window(4, Kind::Chat, "1", Some("bob"))];
        assert_eq!(
            decide(&Request::Focus(Holder::Window(4)), &screen(), &windows),
            Decision::Focus(4)
        );
        assert_eq!(
            decide(&Request::Focus(Holder::Window(5)), &screen(), &windows),
            Decision::Ignore
        );
        assert_eq!(
            decide(&Request::Focus(Holder::Main), &screen(), &windows),
            Decision::FocusMain
        );
    }

    #[test]
    fn a_chat_window_is_narrow_and_an_account_window_wide() {
        assert!(size(Kind::Chat)[0] < crate::ui::NARROW_WIDTH);
        assert!(size(Kind::Account)[0] > crate::ui::NARROW_WIDTH);
    }
}
