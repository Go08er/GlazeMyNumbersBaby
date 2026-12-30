//! The number field beside a slider in Settings: its value, to be read and
//! to be typed, as GMNB's (`widgets/number_field.rs`).
//!
//! A typed number counts on Enter and as the focus leaves the field. The
//! window going to the back moves no focus here, so half a number stays half
//! a number until the user is back.

use crate::edit::TextEdit;

pub struct NumberField {
    pub edit: TextEdit,
    /// The text the field was given last: any other is the user's.
    shown: String,
    focused: bool,
}

impl NumberField {
    pub fn new(shown: &str) -> NumberField {
        NumberField {
            edit: TextEdit::number(shown, 0),
            shown: shown.to_string(),
            focused: false,
        }
    }

    /// Shows `text`, the slider's value as it is now.
    pub fn show(&mut self, text: &str) {
        self.shown = text.to_string();
        self.edit.set_text(text);
    }

    /// The focus is in the field now, or not. All its text is selected as it
    /// gets it, as a graph variable's. True if that is news.
    pub fn focus_moved(&mut self, on: bool) -> bool {
        let news = std::mem::replace(&mut self.focused, on) != on;
        if news && on {
            self.edit.select_all();
        }
        news
    }

    pub fn focused(&self) -> bool {
        self.focused
    }

    /// The text the user typed, if any; the old one is back in its place.
    pub fn take(&mut self) -> Option<String> {
        if self.edit.text == self.shown {
            return None;
        }
        let typed = self.edit.text.clone();
        self.edit.set_text(&self.shown);
        Some(typed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is typed over the value is given once, and the old value is back
    /// in the field then; an untouched field gives nothing.
    #[test]
    fn what_is_typed_is_taken_once() {
        let mut f = NumberField::new("14");
        assert!(f.focus_moved(true) && !f.focus_moved(true));
        assert_eq!(f.edit.selected_text(), "14");
        assert_eq!(f.take(), None);
        f.edit.type_in("9");
        assert!(f.focus_moved(false));
        assert_eq!(f.take().as_deref(), Some("9"));
        assert_eq!(f.edit.text, "14");
        assert_eq!(f.take(), None);
        f.edit.replace("");
        assert_eq!(f.take().as_deref(), Some(""));
        f.show("Off");
        assert_eq!(f.edit.text, "Off");
        assert_eq!(f.take(), None);
    }
}
