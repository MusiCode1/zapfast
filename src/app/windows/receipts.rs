//! Which group message's receipts an account's worker follows. Pure.
//!
//! The worker follows the receipts of one message at a time: the group
//! message whose "Message info" is open. Every window can open one, so the
//! one opened last is followed, and once it closes, the one opened before
//! it. The main window tells the worker itself whenever its own changes;
//! what it told counts as heard.

use crate::model::{ChatId, ChatKind, Dialog};

/// A group message: its chat, and its id.
pub type Watch = (ChatId, String);

/// The group message whose receipts a window shows: the one its "Message
/// info" is open on, as [`crate::app::App`] reads it.
pub fn wanted(dialog: Option<&Dialog>) -> Option<Watch> {
    match dialog {
        Some(Dialog::MessageInfo { chat, message })
            if ChatKind::from_id(chat) == ChatKind::Group =>
        {
            Some((chat.clone(), message.clone()))
        }
        _ => None,
    }
}

/// The newest of what is wanted, each with when it was opened.
pub fn newest<W: Clone>(wanted: &[(u64, W)]) -> Option<W> {
    wanted
        .iter()
        .max_by_key(|(since, _)| *since)
        .map(|(_, watch)| watch.clone())
}

/// What to tell the worker now, if anything. `main_told` is what the main
/// window told it itself since the last call; `wanted`, what it should
/// follow.
pub fn tell<W: Clone + PartialEq>(
    heard: &mut Option<W>,
    main_told: Option<Option<W>>,
    wanted: Option<W>,
) -> Option<Option<W>> {
    if let Some(told) = main_told {
        *heard = told;
    }
    if *heard == wanted {
        return None;
    }
    heard.clone_from(&wanted);
    Some(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_message_s_info_wants_its_receipts() {
        let info = |chat: &str| Dialog::MessageInfo {
            chat: chat.to_owned(),
            message: "m".to_owned(),
        };
        assert_eq!(
            wanted(Some(&info("1@g.us"))),
            Some(("1@g.us".to_owned(), "m".to_owned()))
        );
        assert_eq!(wanted(Some(&info("1@s.whatsapp.net"))), None);
        assert_eq!(wanted(Some(&Dialog::NewChat)), None);
        assert_eq!(wanted(None), None);
    }

    #[test]
    fn the_one_opened_last_is_followed() {
        assert_eq!(newest::<&str>(&[]), None);
        assert_eq!(newest(&[(3, "a"), (5, "b"), (4, "c")]), Some("b"));
    }

    #[test]
    fn the_worker_hears_what_it_should_follow_once() {
        let mut heard = None;
        assert_eq!(tell(&mut heard, None, Some("a")), Some(Some("a")));
        assert_eq!(tell(&mut heard, None, Some("a")), None);
        assert_eq!(tell(&mut heard, None, None), Some(None));
        assert_eq!(tell(&mut heard, None, None), None);
    }

    #[test]
    fn what_the_main_window_told_counts_as_heard() {
        let mut heard = Some("w");
        // The main window closed its own and told the worker to follow none,
        // while a window still shows one.
        assert_eq!(tell(&mut heard, Some(None), Some("w")), Some(Some("w")));
        // The main window opened one, newer than the window's.
        assert_eq!(tell(&mut heard, Some(Some("m")), Some("m")), None);
    }
}
