//! Graphing's variable value field: a GTK spin button that reads and shows
//! its value by [`appcore::variable`]'s rules.
//!
//! It takes as its value what it then shows ([`committed`]): GTK reads the
//! field's text again on Enter and as focus leaves, untouched or not
//! (gtkspinbutton.c:1063, :1584 in GTK 4.24.1), so a value with more
//! decimals than it shows would change then, with nothing typed.

use appcore::variable::{committed, shown};
use gtk::prelude::*;

/// Makes `field` write its value as [`shown`] has it, in place of GTK's
/// `%.3f` (always `.` in the C numeric locale GMNB runs in). Connected
/// after [`crate::undo::attach`]: GTK's `output` is "first handler to say
/// it wrote the text wins" (gtkspinbutton.c:551-558), and undo's handler,
/// which leaves the writing to the next, must run first to know the text
/// is the program's.
pub fn write_in_language(field: &gtk::SpinButton, language_separator: char) {
    field.connect_output(move |field| {
        let text = shown(field.value(), language_separator);
        // As GTK's own output: nothing written when it is already the text
        // (gtkspinbutton.c:1761-1762).
        if field.text() != text {
            field.set_text(&text);
        }
        gtk::glib::Propagation::Stop
    });
}

/// Makes `field` read its text by [`committed`]: anything can be typed and
/// pasted (GTK's numeric filter, which lets in only the C locale's `.`, is
/// off), what it reads is taken to the value it shows (three decimals at
/// most), and text it can't read keeps the old value, which GTK then
/// writes back (`IfValid`; gtkspinbutton.c:2551-2558 in GTK 4.24.1).
pub fn read_in_language(field: &gtk::SpinButton, language_separator: char) {
    field.set_numeric(false);
    // Turning numeric off also makes the field's input purpose free-form
    // (gtkspinbutton.c:2283-2286): the input method keeps treating it as a
    // number field, as before.
    if let Some(text) = field.delegate().and_downcast::<gtk::Text>() {
        text.set_input_purpose(gtk::InputPurpose::Number);
        text.set_input_hints(gtk::InputHints::NO_EMOJI);
    }
    // Under IfValid an error keeps the old value. (Under Always, GTK would
    // set one the handler never wrote: gtkspinbutton.c:2527, 2541-2546.)
    field.set_update_policy(gtk::SpinButtonUpdatePolicy::IfValid);
    field.connect_input(move |field| Some(committed(&field.text(), language_separator).ok_or(())));
}
