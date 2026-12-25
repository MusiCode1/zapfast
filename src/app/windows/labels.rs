//! The words of the extra windows. Kept here rather than in the translation
//! catalogs, which upstream owns, so this edition adds no line to them:
//! Hebrew here, English for every other language.

use crate::i18n::Locale;

/// The chat row's menu item.
pub fn open_chat(locale: Locale) -> &'static str {
    match locale {
        Locale::Hebrew => "פתיחה בחלון חדש",
        _ => "Open in new window",
    }
}

/// The account switcher's item for the account called `name`.
pub fn open_account(locale: Locale, name: &str) -> String {
    match locale {
        Locale::Hebrew => format!("פתיחת {name} בחלון חדש"),
        _ => format!("Open {name} in new window"),
    }
}

/// Said when a window cannot be opened.
pub fn open_failed(locale: Locale) -> &'static str {
    match locale {
        Locale::Hebrew => "לא ניתן לפתוח חלון חדש",
        _ => "Could not open a new window",
    }
}

/// Said in an extra window for what only the main window does.
pub fn main_only(locale: Locale) -> &'static str {
    match locale {
        Locale::Hebrew => {
            "אפשר לעשות את זה רק בחלון הראשי. כדי לעשות את זה שם, סגרו קודם את החלון הזה"
        }
        _ => "Only the main window can do this. To do it there, close this window first",
    }
}

/// An extra window's title, after what it shows.
pub fn title(shows: &str) -> String {
    if shows.is_empty() {
        "ZapFast".to_owned()
    } else {
        format!("{shows} – ZapFast")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hebrew_and_the_english_fallback() {
        assert_eq!(open_chat(Locale::Hebrew), "פתיחה בחלון חדש");
        assert_eq!(open_chat(Locale::English), "Open in new window");
        assert_eq!(
            open_account(Locale::Hebrew, "עבודה"),
            "פתיחת עבודה בחלון חדש"
        );
        assert_eq!(
            open_account(Locale::English, "Work"),
            "Open Work in new window"
        );
        assert_eq!(open_failed(Locale::Hebrew), "לא ניתן לפתוח חלון חדש");
        assert_eq!(open_failed(Locale::English), "Could not open a new window");
        assert_eq!(
            main_only(Locale::Hebrew),
            "אפשר לעשות את זה רק בחלון הראשי. כדי לעשות את זה שם, סגרו קודם את החלון הזה"
        );
        assert_eq!(
            main_only(Locale::English),
            "Only the main window can do this. To do it there, close this window first"
        );
    }

    #[test]
    fn a_title_names_what_the_window_shows() {
        assert_eq!(title("Ada"), "Ada – ZapFast");
        assert_eq!(title(""), "ZapFast");
    }
}
