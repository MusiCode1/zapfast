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

/// What the main window told an account's worker, seen now on `now`, an
/// account and what the main window follows there, after `before`. It tells
/// whenever what it follows changes; turning to another account forgets
/// what it followed without telling.
pub fn main_told<A: Clone + PartialEq, W: Clone + PartialEq>(
    before: Option<&(A, Option<W>)>,
    now: &(A, Option<W>),
) -> Option<(A, Option<W>)> {
    if before == Some(now) {
        return None;
    }
    let same = before.is_some_and(|(account, _)| *account == now.0);
    (same || now.1.is_some()).then(|| now.clone())
}

/// The newest of what is wanted, each with when it was opened.
pub fn newest<W>(wanted: &[(u64, W)]) -> Option<&(u64, W)> {
    wanted.iter().max_by_key(|(since, _)| *since)
}

/// What to tell the worker now, if anything, for it to follow `wanted`.
/// `fresh`: what is wanted was just opened, and needs the worker's first
/// answer even if the worker follows it already, since it answers only as
/// it is told.
pub fn tell<W: Clone + PartialEq>(
    heard: &mut Option<W>,
    wanted: Option<W>,
    fresh: bool,
) -> Option<Option<W>> {
    if *heard == wanted && !(fresh && wanted.is_some()) {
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
    fn the_main_window_tells_as_what_it_follows_changes() {
        let seen = |account: &'static str, watch: Option<&'static str>| (account, watch);
        assert_eq!(main_told(None, &seen("a", None)), None);
        assert_eq!(
            main_told(None, &seen("a", Some("m"))),
            Some(seen("a", Some("m")))
        );
        assert_eq!(
            main_told(Some(&seen("a", Some("m"))), &seen("a", Some("m"))),
            None
        );
        assert_eq!(
            main_told(Some(&seen("a", Some("m"))), &seen("a", None)),
            Some(seen("a", None))
        );
        // Turning to another account: the last one's worker was not told.
        assert_eq!(
            main_told(Some(&seen("a", Some("m"))), &seen("b", None)),
            None
        );
        assert_eq!(
            main_told(Some(&seen("a", Some("m"))), &seen("b", Some("n"))),
            Some(seen("b", Some("n")))
        );
    }

    #[test]
    fn the_one_opened_last_is_followed() {
        assert_eq!(newest::<&str>(&[]), None);
        assert_eq!(newest(&[(3, "a"), (5, "b"), (4, "c")]), Some(&(5, "b")));
    }

    #[test]
    fn the_worker_hears_what_it_should_follow_once() {
        let mut heard = None;
        assert_eq!(tell(&mut heard, Some("a"), false), Some(Some("a")));
        assert_eq!(tell(&mut heard, Some("a"), false), None);
        assert_eq!(tell(&mut heard, None, false), Some(None));
        assert_eq!(tell(&mut heard, None, false), None);
        assert_eq!(tell(&mut heard, None, true), None);
    }

    #[test]
    fn a_message_just_opened_again_is_asked_for_again() {
        let mut heard = Some("m");
        assert_eq!(tell(&mut heard, Some("m"), true), Some(Some("m")));
        assert_eq!(heard, Some("m"));
    }
}
