//! The start's guard (Claude's seventeenth review, modules, 17-CB1): a
//! theme that ends GMNB as it starts ends it at every start after, the
//! theme being the one saved, and GMNB can't be started to choose another.
//! A module that asked the compiler for more memory than GMNB's ceiling
//! did (`gmnb_theme::module`'s blocks × locals, now refused unread); what
//! the guard catches is whatever else might.
//!
//! As GMNB starts it notes, in `$XDG_STATE_HOME/gmnb/starting`, the theme
//! it is loading, and once the start is done (that theme's modules ready
//! and a second of it drawn) or GMNB ends as it should, it takes the note
//! away. A note there as GMNB starts says the last start ended before it
//! was done, with that theme: if it is the theme saved, this start shows
//! the base look, the theme is no longer the one chosen, and a toast says
//! so (choosing it again in Settings tries it again). A theme a run asks
//! for itself (`--theme`, `GMNB_THEME`, `GMNB_THEME_DIR`) is loaded all the
//! same. A screenshot's run, which saves nothing, notes nothing.

use std::path::PathBuf;
use std::time::Duration;

/// Where the note is.
fn note() -> PathBuf {
    appcore::dirs::state_dir(crate::DATA_DIR).join("starting")
}

/// The theme the last start was loading as it ended, if it ended before
/// it was done.
pub fn ended_with() -> Option<String> {
    let text = std::fs::read_to_string(note()).ok()?;
    let id = text.trim_end_matches('\n');
    (!id.is_empty()).then(|| id.to_string())
}

/// This start loads `theme` (`""`: the base look, nothing to note).
pub fn starting(theme: &str) {
    if theme.is_empty() {
        done();
        return;
    }
    let note = note();
    if let Some(dir) = note.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&note, theme);
}

/// The start is done, or GMNB ends as it should.
pub fn done() {
    let _ = std::fs::remove_file(note());
}

/// Takes the note away once the start is done: the theme it chose has no
/// compile under way, and a second has passed since (its frames drawn).
pub fn watch(hub: std::rc::Rc<crate::theme::Hub>) {
    let mut settled = 0u32;
    gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
        if hub.compiling() {
            settled = 0;
            return gtk::glib::ControlFlow::Continue;
        }
        settled += 1;
        if settled < 5 {
            return gtk::glib::ControlFlow::Continue;
        }
        done();
        gtk::glib::ControlFlow::Break
    });
}
