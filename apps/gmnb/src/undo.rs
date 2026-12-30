//! Undo in GMNB's text fields from appcore's history (DGMNB's model)
//! instead of GtkText's own (R20-M-04, R20-M-05): the equations, the graph
//! range fields, variables, Date's spin buttons and
//! the converter's unit search, each where DGMNB has a `TextEdit`.
//!
//! GtkText keeps a private undo history no program can add to or keep:
//! `gtk_editable_set_text`, which is what an assistive technology's
//! `SetTextContents` calls (GTK 4.22 `gtkatspieditabletext.c`), clears
//! it, and it takes the first character typed over a selection back apart
//! from the rest of the run (two Ctrl+Z, the field holding that one
//! character in between). So a field [`attach`]ed here has GTK's history
//! off (`enable-undo`), and every change of its text is recorded in an
//! [`appcore::history::History`] as one edit, whatever made it: typing,
//! an input method's commit (the keypad and paste go in that way,
//! [`crate::paste::replace_selection`]), a paste, a drop, a middle click,
//! a cut, Backspace or Delete, and an assistive technology's
//! `SetTextContents`, `InsertText`, `DeleteText`, `CutText` or `PasteText`.
//!
//! An edit is everything one GTK operation does to the text: it begins
//! with its first `insert-text` or `delete-text` (when the text and the
//! selection are read as they were) and ends with the field's one `text`
//! notification. GtkText makes each of its own operations one change (it
//! holds its notifications for it, `begin_change`), and
//! `gtk_editable_set_text` on the field holds the field's: an assistive
//! technology's whole replacement, a deletion and an insertion, is one.
//!
//! A character typed by a key pressed in the field is typing: a run of
//! them is one edit, the first one, over a selection, included. A key
//! that isn't typing (a move, Backspace, Ctrl+A), a click in the field
//! and an undo end a run.
//!
//! Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y ([`appcore::history::chord`]), and
//! GTK's Undo and Redo keys, take the field's own keys over from GtkText's.
//! So do Ctrl+A, C, X and V ([`command`]): GtkText knows them by the
//! character typed, which a Russian, Greek or Hebrew layout has none of.
//! Its context menu has no Undo of GtkText's (GTK 4.22
//! `gtk_text_get_menu_model`: Cut, Copy, Paste, Delete, Select All,
//! Insert Emoji); upstream's equation box has one (Cut, Copy, Paste, Undo,
//! Select All: `EquationInputArea.xaml`, `MathRichEditContextMenu`), so
//! the field's menu gets an Undo, in its own section after GTK's, enabled
//! when there is something to undo, as upstream's (`CanUndo`). (GTK
//! presents neither a GtkText nor anything in it to assistive technology,
//! so that menu, GTK's own entries too, is not in the accessibility tree
//! (GTK 4.22 `gtk_accessible_should_present`); Shift+F10 or the Menu key
//! opens it. An equation's menu is GMNB's own, [`crate::menu::editing`].)
//!
//! A text the program writes itself ([`FieldUndo::write`]: a range field
//! following the graph; GTK clearing the unit search as its list closes,
//! [`FieldUndo::forget`]) is not the user's edit: it ends the history, as
//! GTK's `set_text` ends GTK's and DGMNB's `TextEdit::set_text` its own.
//!
//! A number written back as the field takes it is part of the edit
//! (one Ctrl+Z takes both back). Date's spin buttons tell us through
//! `output`, graph variables through [`FieldUndo::write_back`]. Moving
//! the slider instead starts a new history, as in DGMNB.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use appcore::KeyPress;
use appcore::history::{self, Chord, History, Snapshot};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

/// One field's history ([`attach`]).
pub struct FieldUndo {
    /// The field (an entry, a spin button, a search entry).
    field: glib::WeakRef<gtk::Editable>,
    /// The GtkText it edits through.
    text: glib::WeakRef<gtk::Text>,
    history: RefCell<History>,
    /// The text and the selection as they were before the operation now
    /// changing the field, read at its first insertion or deletion.
    before: RefCell<Option<Snapshot>>,
    /// A key that types was pressed in the field and its character hasn't
    /// gone in yet: the edit it makes is typing.
    typing: Cell<bool>,
    /// Putting back what an undo or a redo goes to: not an edit.
    restoring: Cell<bool>,
    on_restore: OnceCell<Box<dyn Fn()>>,
    /// The program writing the field's text ([`FieldUndo::write`]).
    writing: Cell<bool>,
    /// A spin button's text changed by the user and not yet taken (as a
    /// value) by it.
    untaken: Cell<bool>,
    /// A spin button writing its value as its text (`output`): whether it
    /// takes the user's text ([`FieldUndo::untaken`]), which the text it
    /// writes then is part of.
    output: Cell<Option<bool>>,
    /// The context menu's Undo.
    undo_action: gio::SimpleAction,
}

/// What a key pressed in a field does to its history.
#[derive(Debug, PartialEq, Eq)]
enum KeyRole {
    Undo,
    Redo,
    Does(Command),
    /// It types a character: the edit it makes is typing.
    Types,
    /// Anything else that is a key of its own: a run of typing ends.
    Other,
    /// A modifier by itself, or a key GMNB knows nothing of: nothing.
    Nothing,
}

/// What GtkText's own letter keys do, but for undo and redo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    SelectAll,
    Copy,
    Cut,
    Paste,
}

/// The command of a field's Ctrl+A, C, X or V, its letter known as every
/// shortcut's is ([`KeyPress::lower`]).
fn command(kp: &KeyPress) -> Option<Command> {
    if !kp.ctrl || kp.shift || kp.alt {
        return None;
    }
    match kp.lower()? {
        'a' => Some(Command::SelectAll),
        'c' => Some(Command::Copy),
        'x' => Some(Command::Cut),
        'v' => Some(Command::Paste),
        _ => None,
    }
}

fn key_role(key: gdk::Key, code: u32, mods: gdk::ModifierType) -> KeyRole {
    match key {
        gdk::Key::Undo => return KeyRole::Undo,
        gdk::Key::Redo => return KeyRole::Redo,
        _ => {}
    }
    let Some(kp) = crate::keymap::key_press(key, code, mods) else {
        return KeyRole::Nothing;
    };
    match history::chord(&kp) {
        Some(Chord::Undo) => KeyRole::Undo,
        Some(Chord::Redo) => KeyRole::Redo,
        None if history::types(&kp) => KeyRole::Types,
        None => command(&kp).map_or(KeyRole::Other, KeyRole::Does),
    }
}

/// Marks a field [`attach`] has given its history (the history itself).
const ATTACHED: &str = "gmnb-field-undo";

/// Gives `editable` (a GtkEntry, a GtkSpinButton, a GtkSearchEntry: a field
/// that edits through a GtkText) a [`FieldUndo`] in place of its GtkText's
/// own history; the one it has already, if it has one. Call before the
/// field is shown (its handlers then come before any added when it is
/// realized, [`crate::paste`]'s).
pub fn attach(editable: &(impl IsA<gtk::Editable> + IsA<gtk::Widget>)) -> Rc<FieldUndo> {
    let widget = editable.upcast_ref::<gtk::Widget>();
    // SAFETY: ATTACHED is only ever set, and read, here, always as
    // Rc<FieldUndo>.
    if let Some(field) = unsafe { widget.data::<Rc<FieldUndo>>(ATTACHED) } {
        return unsafe { field.as_ref() }.clone();
    }
    let entry = editable.upcast_ref::<gtk::Editable>();
    let text = entry
        .delegate()
        .and_downcast::<gtk::Text>()
        .expect("the field edits through a GtkText");
    text.set_enable_undo(false);
    let undo_action = gio::SimpleAction::new("undo", None);
    undo_action.set_enabled(false);
    let field = Rc::new(FieldUndo {
        field: entry.downgrade(),
        text: text.downgrade(),
        history: RefCell::default(),
        before: RefCell::default(),
        typing: Cell::new(false),
        restoring: Cell::new(false),
        on_restore: OnceCell::new(),
        writing: Cell::new(false),
        untaken: Cell::new(false),
        output: Cell::new(None),
        undo_action: undo_action.clone(),
    });
    // SAFETY: as above.
    unsafe { widget.set_data(ATTACHED, field.clone()) };

    // The state before an operation, at its first change: GtkText's
    // handlers run after these (the signals run their class handler last).
    let f = field.clone();
    text.connect_insert_text(move |_, _, _| f.begin());
    let f = field.clone();
    text.connect_delete_text(move |_, _, _| f.begin());
    // Its end: one notification of the field's text per operation.
    let f = field.clone();
    entry.connect_notify_local(Some("text"), move |_, _| f.changed());
    // A spin button about to write its value as its text: taking the
    // user's, or given a value from elsewhere. Runs before its default
    // output (this handler leaves the writing to it).
    if let Some(spin) = editable.dynamic_cast_ref::<gtk::SpinButton>() {
        let f = field.clone();
        spin.connect_output(move |_| {
            f.output.set(Some(f.untaken.replace(false)));
            // One that writes nothing (the text is the value already) has
            // no text notification to end it: the next idle does.
            let weak = Rc::downgrade(&f);
            glib::idle_add_local_once(move || {
                if let Some(f) = weak.upgrade() {
                    f.output.set(None);
                }
            });
            glib::Propagation::Proceed
        });
    }

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let f = field.clone();
    keys.connect_key_pressed(move |_, key, code, mods| f.key(key, code, mods));
    widget.add_controller(keys);
    let click = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let f = field.clone();
    click.connect_pressed(move |_, _, _, _| f.history.borrow_mut().end_run());
    widget.add_controller(click);

    // The context menu's Undo, as upstream's equation box has it. Weak:
    // the field holds the action.
    let weak = Rc::downgrade(&field);
    undo_action.connect_activate(move |_, _| {
        if let Some(f) = weak.upgrade() {
            f.step(Chord::Undo);
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&undo_action);
    widget.insert_action_group("field", Some(&actions));
    let section = gio::Menu::new();
    section.append(Some("_Undo"), Some("field.undo"));
    let menu = gio::Menu::new();
    menu.append_section(None, &section);
    // An entry sets its GtkText's menu from its own (with its emoji items);
    // the others leave their GtkText's alone.
    match editable.dynamic_cast_ref::<gtk::Entry>() {
        Some(entry) => entry.set_extra_menu(Some(&menu)),
        None => text.set_extra_menu(Some(&menu)),
    }
    field
}

impl FieldUndo {
    /// The field as it is now.
    fn now(&self) -> Option<Snapshot> {
        let text = self.text.upgrade()?;
        let count = |n: i32| usize::try_from(n).unwrap_or(0);
        Some(Snapshot {
            text: text.text().into(),
            cursor: count(text.position()),
            anchor: count(text.property::<i32>("selection-bound")),
        })
    }

    /// An insertion or a deletion is about to be made: the first of an
    /// operation reads the field as it is before it. One that changes
    /// nothing (the field full) has no text notification to end it: the
    /// next idle does.
    fn begin(self: &Rc<Self>) {
        if self.before.borrow().is_none() {
            let now = self.now();
            self.before.replace(now);
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(f) = weak.upgrade() {
                    f.before.take();
                }
            });
        }
    }

    /// The field's text changed: an operation is over.
    fn changed(&self) {
        let before = self.before.take();
        let typing = self.typing.replace(false);
        let output = self.output.take();
        if self.restoring.get() {
            return;
        }
        let mut history = self.history.borrow_mut();
        match output {
            // A spin button writing back the text it took: part of the
            // user's edit.
            Some(true) => history.end_run(),
            // Its value from elsewhere: the program's text.
            Some(false) => history.clear(),
            None if self.writing.get() => history.clear(),
            None => match (before, self.now()) {
                (Some(before), Some(now)) => {
                    history.record(before, &now.text, now.cursor, typing);
                    self.untaken.set(true);
                }
                _ => history.end_run(),
            },
        }
        self.undo_action.set_enabled(history.can_undo());
    }

    /// A key pressed in the field, as its key controller takes it (and
    /// `GMNB_STEPS` presses it, [`crate::steps`]).
    pub(crate) fn key(
        self: &Rc<Self>,
        key: gdk::Key,
        code: u32,
        mods: gdk::ModifierType,
    ) -> glib::Propagation {
        match key_role(key, code, mods) {
            KeyRole::Undo => self.step(Chord::Undo),
            KeyRole::Redo => self.step(Chord::Redo),
            KeyRole::Does(command) => {
                self.typing.set(false);
                self.history.borrow_mut().end_run();
                self.does(command);
            }
            KeyRole::Types => {
                self.typing.set(true);
                // A key whose character doesn't go in (the field full, an
                // input method composing) types nothing later either.
                let weak = Rc::downgrade(self);
                glib::idle_add_local_once(move || {
                    if let Some(f) = weak.upgrade() {
                        f.typing.set(false);
                    }
                });
                return glib::Propagation::Proceed;
            }
            KeyRole::Other => {
                self.typing.set(false);
                self.history.borrow_mut().end_run();
                return glib::Propagation::Proceed;
            }
            KeyRole::Nothing => return glib::Propagation::Proceed,
        }
        // The field's own keys: GtkText's would undo its (empty) history.
        glib::Propagation::Stop
    }

    /// Does `command` as GtkText's key for it does: the paste is
    /// [`crate::paste`]'s, which stands in for the signal's own.
    fn does(&self, command: Command) {
        let Some(text) = self.text.upgrade() else {
            return;
        };
        match command {
            Command::SelectAll => text.select_region(0, -1),
            Command::Copy => text.emit_copy_clipboard(),
            Command::Cut => text.emit_cut_clipboard(),
            Command::Paste => text.emit_paste_clipboard(),
        }
    }

    /// Take a restored value before recording any further edits.
    pub fn on_restore(&self, take: impl Fn() + 'static) {
        self.on_restore.get_or_init(|| Box::new(take));
    }

    /// Undoes or redoes the field's last edit, if there is one: its text
    /// and selection as they were, told as one change of its text. Date
    /// offsets and graph variables take the text's value.
    fn step(&self, chord: Chord) {
        let (Some(entry), Some(now)) = (self.field.upgrade(), self.now()) else {
            return;
        };
        let was = {
            let mut history = self.history.borrow_mut();
            match chord {
                Chord::Undo => history.undo(now),
                Chord::Redo => history.redo(now),
            }
        };
        if let Some(was) = was {
            self.restoring.set(true);
            {
                let _one_change = entry.freeze_notify();
                entry.set_text(&was.text);
                let at = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
                entry.select_region(at(was.anchor), at(was.cursor));
            }
            if let Some(spin) = entry.dynamic_cast_ref::<gtk::SpinButton>() {
                spin.update();
            } else if let Some(take) = self.on_restore.get() {
                take();
            }
            self.restoring.set(false);
            self.before.take();
            self.output.take();
            self.untaken.set(false);
        }
        self.undo_action
            .set_enabled(self.history.borrow().can_undo());
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        self.history.borrow().can_undo()
    }

    /// Formats the value just typed as part of that edit.
    pub fn write_back(&self, text: &str) {
        self.history.borrow_mut().end_run();
        self.output.set(Some(true));
        self.write(text);
        self.output.set(None);
    }

    /// Writes `text` into the field for the program (not the user's edit):
    /// the field's history ends, as after GTK's `set_text`. The text it
    /// has already is left alone, history and all.
    pub fn write(&self, text: &str) {
        let Some(entry) = self.field.upgrade() else {
            return;
        };
        if entry.text() == text {
            return;
        }
        self.writing.set(true);
        entry.set_text(text);
        self.writing.set(false);
    }

    /// Forgets the field's history: the program wrote its text already
    /// (GTK clearing a drop-down's search as its list closes).
    pub fn forget(&self) {
        self.history.borrow_mut().clear();
        self.untaken.set(false);
        self.undo_action.set_enabled(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The field's keys: its history's chords (and GTK's Undo and Redo
    /// keys), a character typed, and the rest.
    #[test]
    fn key_roles() {
        use gdk::Key as K;
        use gdk::ModifierType as M;
        let ctrl = M::CONTROL_MASK;
        // Russian's я, on the Z key.
        let ya = super::key_role(K::Cyrillic_ya, 44 + 8, ctrl);
        assert_eq!(ya, KeyRole::Undo);
        // The A, C, X and V keys (30, 46, 45 and 47) of Russian, Greek and
        // Hebrew layouts, and Dvorak's C, on another key.
        for (key, place, does) in [
            (K::Cyrillic_ef, 30, Command::SelectAll),
            (K::Cyrillic_es, 46, Command::Copy),
            (K::Cyrillic_che, 45, Command::Cut),
            (K::Cyrillic_em, 47, Command::Paste),
            (K::Greek_alpha, 30, Command::SelectAll),
            (K::Greek_psi, 46, Command::Copy),
            (K::Greek_chi, 45, Command::Cut),
            (K::Greek_omega, 47, Command::Paste),
            (K::hebrew_shin, 30, Command::SelectAll),
            (K::hebrew_bet, 46, Command::Copy),
            (K::hebrew_samech, 45, Command::Cut),
            (K::hebrew_he, 47, Command::Paste),
            (K::c, 23, Command::Copy),
        ] {
            let role = super::key_role(key, place + 8, ctrl);
            assert_eq!(role, KeyRole::Does(does), "{key:?}");
        }
        assert_eq!(super::key_role(K::j, 46 + 8, ctrl), KeyRole::Other);
        let shifted = super::key_role(K::Cyrillic_EF, 30 + 8, ctrl | M::SHIFT_MASK);
        assert_eq!(shifted, KeyRole::Other);
        let key_role = |key, mods| super::key_role(key, 0, mods);
        assert_eq!(key_role(K::z, ctrl), KeyRole::Undo);
        assert_eq!(key_role(K::Z, ctrl | M::SHIFT_MASK), KeyRole::Redo);
        assert_eq!(key_role(K::y, ctrl), KeyRole::Redo);
        assert_eq!(key_role(K::Undo, M::empty()), KeyRole::Undo);
        assert_eq!(key_role(K::Redo, M::empty()), KeyRole::Redo);
        assert_eq!(key_role(K::z, ctrl | M::ALT_MASK), KeyRole::Other);
        assert_eq!(key_role(K::x, M::empty()), KeyRole::Types);
        assert_eq!(key_role(K::plus, M::SHIFT_MASK), KeyRole::Types);
        assert_eq!(key_role(K::a, ctrl), KeyRole::Does(Command::SelectAll));
        assert_eq!(key_role(K::b, ctrl), KeyRole::Other);
        assert_eq!(key_role(K::BackSpace, M::empty()), KeyRole::Other);
        assert_eq!(key_role(K::Left, M::empty()), KeyRole::Other);
        assert_eq!(key_role(K::Shift_L, M::empty()), KeyRole::Nothing);
        assert_eq!(key_role(K::Control_L, M::empty()), KeyRole::Nothing);
    }
}
