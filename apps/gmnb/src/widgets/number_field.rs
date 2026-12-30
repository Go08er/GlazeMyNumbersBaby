//! The number field beside a slider in Settings or Graphing: its value, to be read
//! and to be typed.
//!
//! The field moves the slider and nothing else. What the slider's move does
//! (the setting, saving it, the words for assistive technology) is its
//! handler's, which writes the field ([`NumberField::show`]) as it does for
//! the pointer and the keys.
//!
//! A typed number counts on Enter and as the focus leaves the field, and
//! in Settings only if the text isn't the one the field was given: a slider's 0.4044
//! shows as `40%`, and reading that back as the focus passes through would
//! change it. (GTK's spin button reads its text again each time; hence an
//! entry.) The window going to the back takes the focus from the field too,
//! as GTK tells it, but not the typed text's turn: half a number stays half
//! a number until the user is back.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use appcore::variable::{LIMIT, committed, shown};
use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::inert::Layers;
use crate::undo::FieldUndo;

/// The style class of every such field.
pub const CLASS: &str = "wc-number-field";

/// What a field is made of besides its slider.
pub struct Beside<'a> {
    /// The slider's name, which the field has for assistive technology too.
    pub name: &'a str,
    /// The value now, as it is shown.
    pub shown: &'a str,
    /// The widest texts it shows, which it has room for ([`with_room`]).
    pub widest: &'a [&'a str],
    /// Covered, Settings changes nothing (R15-M-02), by its fields neither.
    pub layers: Rc<Layers>,
}

/// How a field that has the focus was left ([`NumberField::typing`]).
pub struct Typing {
    text: String,
    /// The user has changed it.
    typed: bool,
    /// Where the selection began, and the caret, its other end.
    selection: (i32, i32),
}

/// The number a typed text is, in the slider's own unit.
pub type ReadFn = Box<dyn Fn(&str) -> Option<f64>>;
/// Moves the slider to a number.
pub type SetFn = Box<dyn Fn(&gtk::Scale, f64)>;

enum Read {
    Setting(ReadFn),
    /// The language's decimal separator. A variable can widen its slider.
    Variable(char),
}

/// The number field beside one slider. (It holds its widgets weakly: their
/// handlers hold it.)
pub struct NumberField {
    entry: glib::WeakRef<gtk::Entry>,
    undo: Rc<FieldUndo>,
    scale: glib::WeakRef<gtk::Scale>,
    layers: Rc<Layers>,
    /// The text the field was given last: any other is the user's.
    shown: RefCell<String>,
    /// The number a text is, `None` for one that is none.
    read: Read,
    /// Moves the slider to a number that was typed, in its range.
    set: SetFn,
    /// Told after the field has changed the slider's value.
    changed: RefCell<Option<Box<dyn Fn()>>>,
    /// The next focus selects nothing: it goes on with what is typed.
    leave_selection: Cell<bool>,
}

/// The most characters of a text a field has room for (a range of 1e300
/// shows 300 digits).
const MOST_CHARS: usize = 12;

/// `entry` for its row, as wide as the widest of `texts` is in its font, and
/// the caret. (An entry's own width is so many average digits, and `%` is
/// wider than a digit.) The texts are measured with it, never drawn, in the
/// field's font (style.css, `.wc-number-width`): another theme or text size
/// makes it as wide as it then needs. A longer text shows its start and `…`
/// until the field has the focus, as a graph variable's.
fn with_room(entry: &gtk::Entry, texts: &[&str]) -> gtk::Widget {
    let place = gtk::Overlay::builder()
        .child(&super::fit::value_field(entry))
        .valign(gtk::Align::Center)
        .build();
    for text in texts {
        // Any digit may stand where one does.
        let digit = |c: char| if c.is_ascii_digit() { '0' } else { c };
        let text: String = text.chars().take(MOST_CHARS).map(digit).collect();
        let label = gtk::Label::builder()
            .label(text)
            .css_classes(["wc-number-width", "numeric"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        place.add_overlay(&label);
        place.set_measure_overlay(&label, true);
        // Measured, but never on screen.
        label.set_child_visible(false);
    }
    place.upcast()
}

impl NumberField {
    /// The field beside `scale`, its entry, and that with the room it needs,
    /// for the row.
    pub fn new(
        scale: &gtk::Scale,
        beside: Beside<'_>,
        read: ReadFn,
        set: SetFn,
    ) -> (Rc<Self>, gtk::Entry, gtk::Widget) {
        let entry = gtk::Entry::builder()
            .text(beside.shown)
            .width_chars(0)
            .max_width_chars(0)
            .css_classes([CLASS, "numeric"])
            .build();
        // `-5` reads from left to right in every language, at the end of the
        // row, as the value's label was.
        if let Some(text) = entry.delegate() {
            let start = super::fit::read_left_to_right(&text);
            EntryExt::set_alignment(&entry, 1.0 - start);
        }
        let this = Self::attach(
            &entry,
            scale,
            beside.name,
            beside.layers,
            Read::Setting(read),
            set,
        );
        let place = with_room(&entry, beside.widest);
        (this, entry, place)
    }

    /// Graphing gives its fields a fixed width. They take the number
    /// shown even on leaving an untouched field (EquationInputArea.xaml.cs:486-497).
    pub fn variable(
        scale: &gtk::Scale,
        name: &str,
        value: f64,
        layers: Rc<Layers>,
        separator: char,
    ) -> (Rc<Self>, gtk::Entry) {
        let entry = gtk::Entry::builder()
            .text(shown(value, separator))
            .width_chars(0)
            .max_width_chars(0)
            .input_purpose(gtk::InputPurpose::Number)
            .input_hints(gtk::InputHints::NO_EMOJI)
            .css_classes(["wc-var-value"])
            .build();
        // The slider must take the number even past its ends. The graph
        // widens the variable to match when told (Variable::set_value).
        let set = Box::new(|s: &gtk::Scale, x: f64| {
            let adj = s.adjustment();
            adj.set_lower(adj.lower().min(x));
            adj.set_upper(adj.upper().max(x));
            s.set_value(x);
        });
        let this = Self::attach(&entry, scale, name, layers, Read::Variable(separator), set);
        // Just as the spin button did, take an undo or redo at once.
        let field = Rc::downgrade(&this);
        this.undo.on_restore(move || {
            if let Some(field) = field.upgrade() {
                field.take();
            }
        });
        (this, entry)
    }

    fn attach(
        entry: &gtk::Entry,
        scale: &gtk::Scale,
        name: &str,
        layers: Rc<Layers>,
        read: Read,
        set: SetFn,
    ) -> Rc<Self> {
        entry.update_property(&[gtk::accessible::Property::Label(name)]);
        let this = Rc::new(NumberField {
            undo: crate::undo::attach(entry),
            entry: entry.downgrade(),
            scale: scale.downgrade(),
            layers,
            shown: RefCell::new(entry.text().into()),
            read,
            set,
            changed: RefCell::default(),
            leave_selection: Cell::new(false),
        });
        this.listen(entry);
        // A press on this slider replaces the draft. Before GtkRange
        // takes focus (gtkrange.c:2036), or leaving the field would
        // apply it first and Volume would play two previews.
        let press = gtk::GestureClick::new();
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let field = Rc::downgrade(&this);
        press.connect_pressed(move |_, _, _, _| {
            if let Some(field) = field.upgrade().filter(|f| f.has_focus()) {
                field.put_back();
            }
        });
        scale.add_controller(press);
        this
    }

    /// `f` is called after each change the field makes, once.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.changed.replace(Some(Box::new(f)));
    }

    /// Shows `text`, the value as it is now.
    pub fn show(&self, text: &str) {
        if *self.shown.borrow() != text {
            self.shown.replace(text.to_string());
        }
        self.undo.write(text);
    }

    /// What is typed and selected, if the field has the focus: for the
    /// field that takes this one's place.
    pub fn typing(&self) -> Option<Typing> {
        let entry = self.entry.upgrade().filter(|_| self.has_focus())?;
        Some(Typing {
            text: entry.text().into(),
            typed: self.typed().is_some(),
            selection: (entry.selection_bound(), entry.position()),
        })
    }

    /// Has the focus in place of a field that was built again, and goes on
    /// where that one was left ([`Self::typing`]); with `None`, or another
    /// value than was shown, as a field that has just been given the focus.
    /// One that isn't shown stays as it is: GTK would give it the focus, and
    /// what is typed would go where nobody sees it.
    pub fn take_over(&self, was: Option<Typing>) {
        let Some(entry) = self.entry.upgrade().filter(WidgetExt::is_visible) else {
            return;
        };
        let was = was.filter(|was| was.typed || entry.text() == was.text);
        self.leave_selection.set(was.is_some());
        if !entry.grab_focus() {
            self.leave_selection.set(false);
            return;
        }
        if let Some(was) = was {
            self.undo.write(&was.text);
            let (from, caret) = was.selection;
            entry.select_region(from, caret);
        }
    }

    /// Whether the window's focus is in the field, the window in use or not.
    fn has_focus(&self) -> bool {
        let Some(entry) = self.entry.upgrade() else {
            return false;
        };
        let focus = entry.root().and_then(|r| r.focus());
        focus.is_some_and(|f| f.is_ancestor(&entry))
    }

    fn listen(self: &Rc<Self>, entry: &gtk::Entry) {
        // Held here: the field lives as long as its widget does.
        let f = self.clone();
        entry.connect_activate(move |entry| {
            f.take();
            if matches!(f.read, Read::Setting(_)) {
                entry.select_region(0, -1);
            }
        });
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(f) = weak.upgrade() {
                f.select_soon();
            }
        });
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            let Some(f) = weak.upgrade() else { return };
            if f.has_focus() {
                // The window went to the back: its focus is the field's
                // still, and typing goes on where it was.
                f.leave_selection.set(true);
            } else {
                f.take();
                f.select_nothing();
            }
        });
        entry.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        // Before the row, whose list the arrows move in, and before
        // Settings, which Escape closes.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| match weak.upgrade() {
            Some(f) if f.key(key, mods) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        entry.add_controller(keys);
    }

    /// All its text selected, once the click that gave it the focus is
    /// over, as a graph variable's field.
    fn select_soon(self: &Rc<Self>) {
        if self.leave_selection.replace(false) {
            return;
        }
        let weak: Weak<Self> = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if let Some(f) = weak.upgrade() {
                f.select_all();
            }
            glib::ControlFlow::Break
        });
    }

    /// Whether the field takes `key`: Up and Down, the slider's step, and
    /// Escape while something is typed.
    fn key(&self, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        use gdk::ModifierType as M;
        let variable = matches!(self.read, Read::Variable(_));
        // Ctrl+Home and Ctrl+End belong to the text inside the field.
        let ctrl = variable && mods.difference(M::LOCK_MASK) == M::CONTROL_MASK;
        match key {
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up if ctrl => self.change(f64::INFINITY),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down if ctrl => self.change(f64::NEG_INFINITY),
            _ if mods.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SHIFT_MASK | M::SUPER_MASK) => {
                return false;
            }
            gdk::Key::Up | gdk::Key::KP_Up => self.change(1.0),
            gdk::Key::Down | gdk::Key::KP_Down => self.change(-1.0),
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up if variable => self.change(10.0),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down if variable => self.change(-10.0),
            gdk::Key::Escape if self.typed().is_some() => self.put_back(),
            _ => return false,
        }
        // As in the old variable field, Escape reselects the number.
        // Stepping leaves the caret where writing the value put it.
        if !variable || key == gdk::Key::Escape {
            self.select_all();
        }
        true
    }

    fn select_all(&self) {
        if let Some(entry) = self.entry.upgrade() {
            entry.select_region(0, -1);
        }
    }

    /// Left, it isn't marked any more: GTK goes on showing what was selected.
    fn select_nothing(&self) {
        if let Some(entry) = self.entry.upgrade() {
            let at = match self.read {
                Read::Variable(_) => entry.position(),
                Read::Setting(_) => 0,
            };
            entry.select_region(at, at);
        }
    }

    /// The user's text, if it isn't the one the field was given.
    fn typed(&self) -> Option<String> {
        let text = self.entry.upgrade()?.text();
        (*self.shown.borrow() != text).then(|| text.into())
    }

    /// The old value's text again.
    fn put_back(&self) {
        let shown = self.shown.borrow().clone();
        self.undo.write(&shown);
    }

    /// The typed number's turn: the slider goes to it, or to the nearest
    /// end; a text that is no number gives way to the old value.
    fn take(&self) {
        self.change(0.0);
    }

    /// The slider goes to the number typed, if there is one, and from there
    /// `steps` of its steps on. Those are from the number the field shows:
    /// from 43 % to 48 % where the slider may stand there (a theme's by its
    /// `fine`), though the slider's own keys go to its stops.
    fn change(&self, steps: f64) {
        let (Some(scale), Some(entry)) = (self.scale.upgrade(), self.entry.upgrade()) else {
            return;
        };
        let read = match &self.read {
            Read::Setting(read) => read,
            Read::Variable(point) => {
                if self.layers.covers(&entry) {
                    return;
                }
                let mut x = committed(&entry.text(), *point).unwrap_or(scale.value());
                if steps == 0.0 {
                    self.undo.write_back(&shown(x, *point));
                } else {
                    let to = x + steps * scale.adjustment().step_increment();
                    let text = shown(to.clamp(-LIMIT, LIMIT), *point);
                    self.undo.write(&text);
                    x = committed(&text, *point).unwrap_or(x);
                }
                (self.set)(&scale, x);
                return;
            }
        };
        let typed = self.typed();
        // The old text first: what the slider's handler writes comes over
        // it, and nothing does if the value stays.
        self.put_back();
        if self.layers.covers(&entry) {
            return;
        }
        let was = scale.value();
        let typed = typed.and_then(|text| read(&text));
        let shown = || read(&self.shown.borrow());
        let from = if steps == 0.0 {
            typed
        } else {
            typed.or_else(shown)
        };
        if let Some(from) = from {
            let range = scale.adjustment();
            let allowed = |n: f64| n.clamp(range.lower(), range.upper());
            let to = allowed(from) + steps * range.step_increment();
            (self.set)(&scale, allowed(to));
        }
        if scale.value() != was
            && let Some(changed) = self.changed.borrow().as_ref()
        {
            changed();
        }
    }
}
