//! Where what is remembered about a staged picture belongs. Pure.
//!
//! Each window remembers, beside its composer, things about the pictures
//! staged there: the original of one cropped before, an edit being saved,
//! an edit not kept yet. A draft moves between windows as its chat opens in
//! one and is left in another, and what is remembered about its pictures
//! moves with it. Left behind, it would let the window the draft went to
//! send a picture as it was before its edit.

use std::collections::HashMap;
use std::hash::Hash;

/// Gives `here` the entries for what is staged in it, from `there`, and
/// gives `there` every other entry of `here`: they are about drafts parked
/// with their chats, which the main window keeps.
pub fn settle<K: Copy + Eq + Hash, V>(
    here: &mut HashMap<K, V>,
    there: &mut HashMap<K, V>,
    staged: &[K],
) {
    let leaving: Vec<K> = here
        .keys()
        .filter(|id| !staged.contains(*id))
        .copied()
        .collect();
    for id in leaving {
        if let Some(value) = here.remove(&id) {
            there.insert(id, value);
        }
    }
    for id in staged {
        if let Some(value) = there.remove(id) {
            // What `here` has is newer: the picture is staged there.
            here.entry(*id).or_insert(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_staged_comes_here_and_the_rest_goes() {
        let mut here = HashMap::from([(1, "here"), (2, "parked")]);
        let mut there = HashMap::from([(3, "staged here now"), (4, "elsewhere")]);
        settle(&mut here, &mut there, &[1, 3]);
        assert_eq!(here, HashMap::from([(1, "here"), (3, "staged here now")]));
        assert_eq!(there, HashMap::from([(2, "parked"), (4, "elsewhere")]));
    }

    #[test]
    fn nothing_staged_gives_everything_back() {
        let mut here = HashMap::from([(1, 'a'), (2, 'b')]);
        let mut there = HashMap::new();
        settle(&mut here, &mut there, &[]);
        assert!(here.is_empty());
        assert_eq!(there.len(), 2);
    }

    #[test]
    fn an_entry_staged_here_stays_rather_than_an_older_one() {
        let mut here = HashMap::from([(1, "new")]);
        let mut there = HashMap::from([(1, "old")]);
        settle(&mut here, &mut there, &[1]);
        assert_eq!(here, HashMap::from([(1, "new")]));
        assert!(there.is_empty());
    }
}
