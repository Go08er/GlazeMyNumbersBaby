//! The access keys on screen: the hints a tap on Alt shows, each on its
//! control. What they are and what a key does to them is
//! [`appcore::access`]'s, which DGMNB shares.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use appcore::KeyPress;
use appcore::access::{AccessKeys, Step, Target};
use gtk::prelude::*;
use gtk::{gdk, glib, graphene};

/// A control that has an access key, and the widget it is.
pub type Control = (Target, gtk::Widget);

/// The controls that can be pressed now.
type Controls = Box<dyn Fn() -> Vec<Control>>;

/// A hint shown: its control, and where it was put.
type Hint = (Target, gtk::Label, (f32, f32));

/// The hints of one window.
pub struct Hints {
    /// Over the window's content; it takes no input.
    pub layer: gtk::Fixed,
    keys: RefCell<AccessKeys>,
    controls: RefCell<Option<Controls>>,
    shown: RefCell<Vec<Hint>>,
    /// Kept in place each frame while they show: the History sheet slides
    /// in under them.
    following: Cell<bool>,
}

impl Hints {
    pub fn new() -> Rc<Hints> {
        let layer = gtk::Fixed::new();
        layer.set_can_target(false);
        layer.set_can_focus(false);
        Rc::new(Hints {
            layer,
            keys: RefCell::default(),
            controls: RefCell::default(),
            shown: RefCell::default(),
            following: Cell::new(false),
        })
    }

    /// Where the controls come from.
    pub fn set_controls(&self, f: impl Fn() -> Vec<Control> + 'static) {
        self.controls.replace(Some(Box::new(f)));
    }

    /// The controls on screen that can be pressed now, and are in the
    /// layer that has the keyboard: what the sidebar or the History sheet
    /// covers takes no focus while it does.
    fn controls(&self) -> Vec<Control> {
        let controls = self.controls.borrow();
        let all = controls.as_ref().map_or_else(Vec::new, |f| f());
        let reached = |w: &gtk::Widget| {
            std::iter::successors(Some(w.clone()), |w| w.parent()).all(|w| w.can_focus())
        };
        all.into_iter()
            .filter(|(_, w)| w.is_mapped() && w.is_sensitive() && reached(w))
            .collect()
    }

    /// A key going down or coming up, as GTK tells it: Alt's own, or one
    /// that comes between and makes it no tap.
    pub fn watch(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType, down: bool) {
        use gdk::ModifierType as M;
        if !matches!(key, gdk::Key::Alt_L | gdk::Key::Alt_R) {
            self.keys.borrow_mut().disarm();
        } else if down {
            let held = M::CONTROL_MASK | M::SHIFT_MASK | M::SUPER_MASK;
            self.keys.borrow_mut().alt_down(!mods.intersects(held));
        } else {
            let any = !self.controls().is_empty();
            self.keys.borrow_mut().alt_up(any);
            self.follow();
        }
    }

    /// The hints go ([`AccessKeys::end`]).
    pub fn end(&self) {
        self.keys.borrow_mut().end();
        self.place();
    }

    /// A key press, before anything else of the window's has it; true if
    /// it was theirs.
    pub fn key(self: &Rc<Self>, kp: &KeyPress) -> bool {
        let controls = if self.keys.borrow().shown() || kp.alt {
            self.controls()
        } else {
            Vec::new()
        };
        let targets: Vec<Target> = controls.iter().map(|(t, _)| *t).collect();
        let step = self.keys.borrow_mut().key(kp, &targets);
        self.follow();
        match step {
            Step::Pass => false,
            Step::Taken => true,
            Step::Invoke(target) => {
                if let Some((_, w)) = controls.into_iter().find(|(t, _)| *t == target) {
                    press(&w);
                }
                true
            }
        }
    }

    /// Puts the hints on their controls, now and each frame while they
    /// show.
    fn follow(self: &Rc<Self>) {
        self.place();
        if self.keys.borrow().shown() && !self.following.replace(true) {
            let weak = Rc::downgrade(self);
            self.layer.add_tick_callback(move |_, _| {
                let Some(this) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                this.place();
                if this.keys.borrow().shown() {
                    glib::ControlFlow::Continue
                } else {
                    this.following.set(false);
                    glib::ControlFlow::Break
                }
            });
        }
    }

    /// A label on each control that has a hint now, under its middle, as
    /// DGMNB draws them (`Frame::key_tip`).
    fn place(&self) {
        let wanted: Vec<(Target, &str, graphene::Rect)> = if self.keys.borrow().shown() {
            let keys = self.keys.borrow();
            self.controls()
                .into_iter()
                .filter_map(|(t, w)| Some((t, keys.hint(t)?, in_view(&w, &self.layer)?)))
                .collect()
        } else {
            Vec::new()
        };
        let mut shown = self.shown.borrow_mut();
        shown.retain(|(t, label, _)| {
            let keep = wanted
                .iter()
                .any(|(w, letters, _)| w == t && label.text() == *letters);
            if !keep {
                self.layer.remove(label);
            }
            keep
        });
        let room = (self.layer.width() as f32, self.layer.height() as f32);
        for (target, letters, r) in wanted {
            let have = shown.iter().position(|(t, _, _)| *t == target);
            let i = have.unwrap_or_else(|| {
                // A tooltip to the stylesheet (`background`: GTK's own
                // look for one, where the style leaves it that); the
                // control's own name is what is read out.
                let label = gtk::Label::builder()
                    .label(letters)
                    .css_name("tooltip")
                    .css_classes(["background"])
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                self.layer.put(&label, 0.0, 0.0);
                shown.push((target, label, (0.0, 0.0)));
                shown.len() - 1
            });
            let (_, label, at) = &mut shown[i];
            let (_, size) = label.preferred_size();
            let (w, h) = (size.width() as f32, size.height() as f32);
            let to = (
                (r.x() + (r.width() - w) / 2.0).clamp(0.0, (room.0 - w).max(0.0)),
                (r.y() + r.height() - h / 2.0).clamp(0.0, (room.1 - h).max(0.0)),
            );
            if *at != to {
                *at = to;
                self.layer.move_(label, f64::from(to.0), f64::from(to.1));
            }
        }
    }

    /// The hints on screen, for `GMNB_STEPS`' `hints`.
    pub fn letters(&self) -> Vec<String> {
        let shown = self.shown.borrow();
        shown.iter().map(|(_, l, _)| l.text().to_string()).collect()
    }

    /// Ends the hints as the pointer is used in `win`, and as it loses the
    /// keyboard.
    pub fn end_with(self: &Rc<Self>, win: &(impl IsA<gtk::Window> + IsA<gtk::Widget>)) {
        let pointer = gtk::EventControllerLegacy::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        pointer.connect_event(move |_, event| {
            use gdk::EventType as E;
            let used = matches!(
                event.event_type(),
                E::ButtonPress | E::TouchBegin | E::Scroll
            );
            if used && let Some(this) = weak.upgrade() {
                this.end();
            }
            glib::Propagation::Proceed
        });
        win.add_controller(pointer);
        let weak = Rc::downgrade(self);
        win.connect_is_active_notify(move |w| {
            if !w.is_active()
                && let Some(this) = weak.upgrade()
            {
                this.end();
            }
        });
    }
}

/// Where what shows of `w` is in `layer`; none if most of it is scrolled out
/// of its list.
fn in_view(w: &gtk::Widget, layer: &gtk::Fixed) -> Option<graphene::Rect> {
    let r = w.compute_bounds(layer)?;
    match w.ancestor(gtk::ScrolledWindow::static_type()) {
        Some(list) => {
            let view = list.compute_bounds(layer)?;
            r.intersection(&view)
                .filter(|_| view.contains_point(&r.center()))
        }
        None => Some(r),
    }
}

/// Presses `w` at once: a button as a click does, a row as Enter does.
fn press(w: &gtk::Widget) {
    match w.downcast_ref::<gtk::Button>() {
        Some(button) => button.emit_clicked(),
        None => {
            w.activate();
        }
    }
}
