//! What Settings paces, so that the window draws and takes its input
//! between the theme's calls and a slider's changes:
//!
//! - [`Turns`]: the theme's `visible` and `preview` calls, one a pass. The
//!   first pass runs at once (but for what comes many at a time from
//!   outside Settings: a tile's scale changing); each of the rest is an
//!   idle callback of its own, after the window has drawn and taken its
//!   input. Whether rows are shown is asked first, then the tiles, each in
//!   order.
//! - [`OnceAFrame`]: the latest value of something that changes faster
//!   than the screen (the Background opacity being dragged), applied once
//!   a frame.
//!
//! Nothing here runs while Settings is closed. A pass is queued only by
//! Settings itself, and [`Turns::stop`] removes it when Settings closes; a
//! value waiting for its frame is applied at once when its widget goes
//! off screen ([`OnceAFrame::flush`]).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use crate::theme::Hub;

/// One call Settings has to make of the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Whether option row `n` is shown: its `visible`.
    Visible(usize),
    /// Tile `n`'s picture: its option's `preview`.
    Tile(usize),
}

/// What is still to be asked, each once: rows first (whether they are
/// shown moves everything under them), then tiles, each in the order
/// asked.
#[derive(Debug, Default)]
pub struct Queue {
    visible: VecDeque<usize>,
    tiles: VecDeque<usize>,
}

impl Queue {
    /// Asks for `ask`, unless it is waiting already.
    pub fn ask(&mut self, ask: Ask) {
        let (list, n) = match ask {
            Ask::Visible(n) => (&mut self.visible, n),
            Ask::Tile(n) => (&mut self.tiles, n),
        };
        if !list.contains(&n) {
            list.push_back(n);
        }
    }

    /// The next thing to ask.
    pub fn next(&mut self) -> Option<Ask> {
        self.visible
            .pop_front()
            .map(Ask::Visible)
            .or_else(|| self.tiles.pop_front().map(Ask::Tile))
    }

    pub fn is_empty(&self) -> bool {
        self.visible.is_empty() && self.tiles.is_empty()
    }

    pub fn len(&self) -> usize {
        self.visible.len() + self.tiles.len()
    }

    pub fn clear(&mut self) {
        self.visible.clear();
        self.tiles.clear();
    }
}

/// How a pass went: what it asked, and the time it took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    pub asked: u32,
    pub used: Duration,
}

/// Settings' calls of the theme, one a pass.
pub struct Turns {
    queue: RefCell<Queue>,
    /// The idle callback the next pass runs in, while one is waiting.
    idle: RefCell<Option<glib::SourceId>>,
}

impl Turns {
    pub fn new() -> Rc<Turns> {
        Rc::new(Turns {
            queue: RefCell::default(),
            idle: RefCell::default(),
        })
    }

    /// Asks for `ask` in a pass to come ([`Turns::go`]).
    pub fn ask(&self, ask: Ask) {
        self.queue.borrow_mut().ask(ask);
    }

    /// Forgets everything waiting, and the pass it was waiting for.
    pub fn stop(&self) {
        self.queue.borrow_mut().clear();
        if let Some(id) = self.idle.borrow_mut().take() {
            id.remove();
        }
    }

    /// One pass now, and if anything is left, the rest in passes to come,
    /// each in an idle callback of its own. `answer` makes one call; `done`
    /// is called once the last of the passes to come is done (what they
    /// made is shown then: Astra's fifth review, item 6, as the caller
    /// showed what the first pass made alone).
    /// While a pass is waiting already, what was asked waits for it:
    /// however many changes come in one turn of the main loop, they cost
    /// one pass there. Not `now`, the first pass waits too: for what comes
    /// many at a time from outside Settings in one turn (each tile's scale
    /// changing as the window goes to another screen), each of which would
    /// else find the queue empty after its own pass, and run one of its own
    /// (Astra's tenth review, item 1: 16 tiles of 6 ms held the window
    /// 96 ms).
    pub fn go(self: &Rc<Self>, now: bool, answer: Rc<dyn Fn(Ask)>, done: Rc<dyn Fn()>) {
        if self.idle.borrow().is_some() {
            return;
        }
        let asked = !self.queue.borrow().is_empty();
        let waits = if now { self.run(&*answer) } else { asked };
        if !waits {
            // The first pass did it all: what it made is shown now (Gemini's
            // eighth review, item 3: a change of the accent, the light or the
            // dark, or the opacity drew every tile in the first pass, and
            // what they noted wasn't shown).
            if asked {
                done();
            }
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::idle_add_local(move || {
            let Some(turns) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if turns.run(&*answer) {
                return glib::ControlFlow::Continue;
            }
            // Done: the source goes as this returns.
            turns.idle.borrow_mut().take();
            done();
            glib::ControlFlow::Break
        });
        *self.idle.borrow_mut() = Some(id);
    }

    /// One pass, of one call: whether anything is left.
    fn run(&self, answer: &dyn Fn(Ask)) -> bool {
        let start = Instant::now();
        // (Not borrowed while answering: an answer may ask for more.)
        let Some(next) = self.queue.borrow_mut().next() else {
            return false;
        };
        answer(next);
        let left = self.queue.borrow().len();
        if let Some(hub) = Hub::current() {
            hub.settings_pass(
                Pass {
                    asked: 1,
                    used: start.elapsed(),
                },
                left == 0,
            );
        }
        left > 0
    }
}

/// The latest value of something that changes faster than the screen
/// shows it, applied once a frame: on the frame clock of the widget it
/// belongs to, at the next frame after it changed.
pub struct OnceAFrame<T: Copy + 'static> {
    latest: Cell<Option<T>>,
    tick: RefCell<Option<gtk::TickCallbackId>>,
    apply: Box<dyn Fn(T)>,
}

impl<T: Copy + 'static> OnceAFrame<T> {
    /// For values of `widget`, which `apply` puts into effect. Off screen,
    /// a value waiting for its frame is applied at once.
    pub fn new(widget: &impl IsA<gtk::Widget>, apply: impl Fn(T) + 'static) -> Rc<Self> {
        let this = Rc::new(OnceAFrame {
            latest: Cell::new(None),
            tick: RefCell::default(),
            apply: Box::new(apply),
        });
        let weak = Rc::downgrade(&this);
        widget.connect_unmap(move |_| {
            if let Some(this) = weak.upgrade() {
                this.flush();
            }
        });
        this
    }

    /// `value` is the latest: it is applied at the next frame, with
    /// whatever else came before then dropped.
    pub fn set(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, value: T) {
        self.latest.set(Some(value));
        if self.tick.borrow().is_some() {
            return;
        }
        if !widget.is_mapped() {
            // No frames to wait for.
            self.flush();
            return;
        }
        let weak = Rc::downgrade(self);
        let id = widget.add_tick_callback(move |_, _| {
            if let Some(this) = weak.upgrade() {
                // The callback goes as this returns.
                this.tick.borrow_mut().take();
                if let Some(value) = this.latest.take() {
                    (this.apply)(value);
                }
            }
            glib::ControlFlow::Break
        });
        *self.tick.borrow_mut() = Some(id);
    }

    /// Applies at once what is waiting for its frame, if anything is.
    pub fn flush(&self) {
        if let Some(id) = self.tick.borrow_mut().take() {
            id.remove();
        }
        if let Some(value) = self.latest.take() {
            (self.apply)(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_asked_before_tiles_and_nothing_twice() {
        let mut q = Queue::default();
        for ask in [
            Ask::Tile(0),
            Ask::Tile(1),
            Ask::Visible(3),
            Ask::Tile(0),
            Ask::Visible(1),
            Ask::Visible(3),
        ] {
            q.ask(ask);
        }
        assert_eq!(q.len(), 4);
        let order: Vec<Ask> = std::iter::from_fn(|| q.next()).collect();
        assert_eq!(
            order,
            [Ask::Visible(3), Ask::Visible(1), Ask::Tile(0), Ask::Tile(1)]
        );
        assert!(q.is_empty());
    }
}
