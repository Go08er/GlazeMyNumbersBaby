//! When a layer is drawn again (docs/theming.md, "Asking for the next
//! frame"): the policy, as a state machine with no clock of its own. The
//! app tells it the time and what the window is doing, and does what it
//! answers: arm a timer, watch the display's frames, or nothing.
//!
//! One [`Clock`] per layer. Around every frame the app calls
//! [`Clock::begin`] and [`Clock::end`]; when the timer or a display frame
//! it armed comes round, [`Clock::fire`]; and when what the window is
//! doing changes, [`Clock::conditions`].
//!
//! A layer whose `draw` returns `nil` leaves nothing behind: `end`
//! answers [`Wait::None`] and no source is asked for.

/// The most `frame.dt` ever is. (The layer's animations are played by a
/// clock of their own, which a longer wait asked for moves on the whole
/// wait: [`Timing::play`].)
pub const MAX_DT: f64 = 0.25;
/// A wait of this long or more uses a plain timer, so that a slow drift
/// doesn't keep the toolkit's frame clock running.
pub const TIMER_FROM: f64 = 1.0 / 30.0;
/// A wait shorter than this is "the next frame".
pub const NEXT_FRAME_BELOW: f64 = 1.0 / 60.0;
/// "Next frame" is the display's refresh, at most this many a second.
pub const MAX_RATE: f64 = 120.0;
/// How much early a frame may come and still count as due: a 120 Hz
/// display's frames are not exactly 1/120 s apart.
const SLACK: f64 = 0.0005;

/// What the window is doing, as far as animating goes. (Whether it is the
/// one in use, and how long it has been left alone, are no part of it: a
/// layer goes on moving for as long as the window can be seen.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conditions {
    /// The layer's widget is on screen.
    pub mapped: bool,
    /// The compositor says nobody can see the window (xdg_toplevel's
    /// `suspended`). KWin says so of a locked screen, a display asleep,
    /// another desktop and a minimised window, GNOME of any window hidden
    /// or covered for 3 s, sway, weston and niri never. There, and for what
    /// KWin doesn't say, it goes by the display's frames: sway and weston
    /// send a hidden window none, and a layer stops; niri sends it about one
    /// a second, and a layer goes on at that rate.
    pub suspended: bool,
    /// The desktop allows motion (and `GMNB_STILL` isn't set).
    pub motion: bool,
}

impl Conditions {
    /// Whether requests for frames are honoured now.
    pub fn run(&self) -> bool {
        self.mapped && !self.suspended && self.motion
    }
}

/// What the app arms after a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// Nothing: no timer, no frame callback.
    None,
    /// The display's next frames, until [`Clock::fire`] says to draw.
    Frame,
    /// A plain timer of this many seconds.
    Timer(f64),
}

/// What to do when the timer or a display frame comes round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fire {
    /// Draw the layer now.
    Draw,
    /// Too early (a display faster than [`MAX_RATE`]): keep watching.
    NotYet,
    /// The request waits (the window isn't seen): disarm.
    Hold,
    /// Nothing is pending: disarm.
    Idle,
}

/// What a change of [`Conditions`] asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// A waiting request can go on: draw the layer once (`dt` will be 0).
    Draw,
    /// A pending request must wait: disarm.
    Disarm,
}

/// The times a frame is told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// Seconds this layer has spent animating.
    pub time: f64,
    /// Seconds since the layer's previous frame, if that frame asked for
    /// another and the clock has run since; else 0. Never more than
    /// [`MAX_DT`].
    pub dt: f64,
    /// Where the animations the layer draws on its clock are (a picture's
    /// animation drawn with no `time`): its animation clock, which the
    /// theme isn't told. It moves on by the time that has passed since the
    /// frame before, as `time` does, up to [`MAX_DT`] or the wait that
    /// frame asked for if that is longer: a layer woken for an animation's
    /// frame 20 s on finds it 20 s on, where `time` is 0.25 s on. (The
    /// coordinator's ruling 4, round 23: an animation's frames last as long
    /// as its file says, and `frame.dt` stays 0.3's. Moved by `dt`, the
    /// wake drew the frame it had again and waited again: in 0.3 a frame of
    /// 1 s lasted 2.5 s, one of 10 s some 205 s.) Never ahead of the wait,
    /// so a stall past it moves the animation no further, as it moves
    /// `time` no further. Whenever the waits asked for are a quarter of a
    /// second or less, it is `time`.
    pub play: f64,
    /// How far `play` moved since the frame before.
    pub play_dt: f64,
}

/// One layer's clock.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    time: f64,
    /// The animation clock ([`Timing::play`]).
    play: f64,
    /// When the previous frame was drawn, if it asked for another and the
    /// clock has run since.
    since: Option<f64>,
    /// The wait that frame asked for, as armed: the most the animation
    /// clock moves on at the next frame, if it is more than [`MAX_DT`].
    asked: f64,
    /// The pending request: when it is due.
    due: Option<f64>,
    /// The pending request waits for the conditions.
    held: bool,
}

impl Clock {
    pub fn new() -> Clock {
        Clock::default()
    }

    /// Seconds this layer has spent animating.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Where the layer's animations are ([`Timing::play`]).
    pub fn play(&self) -> f64 {
        self.play
    }

    /// Whether a request is pending (armed or waiting).
    pub fn pending(&self) -> bool {
        self.due.is_some()
    }

    /// Whether the pending request waits for the conditions.
    pub fn held(&self) -> bool {
        self.due.is_some() && self.held
    }

    /// A frame is about to be drawn at `now` (seconds, from any fixed
    /// point): what it is told.
    pub fn begin(&mut self, now: f64, c: Conditions) -> Timing {
        let (dt, play_dt) = match self.since {
            Some(then) if c.motion => (
                (now - then).clamp(0.0, MAX_DT),
                (now - then).clamp(0.0, MAX_DT.max(self.asked)),
            ),
            _ => (0.0, 0.0),
        };
        if !c.motion {
            // A still picture shows an animation's first frame: when motion
            // comes back it goes on from that one.
            self.play = 0.0;
        }
        self.time += dt;
        self.play += play_dt;
        Timing {
            time: self.time,
            dt,
            play: self.play,
            play_dt,
        }
    }

    /// The frame drawn at `now` returned `again`: `None` (nil), or
    /// seconds. It replaces whatever was pending.
    pub fn end(&mut self, now: f64, again: Option<f64>, c: Conditions) -> Wait {
        self.due = None;
        self.since = None;
        self.held = false;
        // Under reduced motion what a hook returns is ignored.
        let Some(asked) = again.filter(|_| c.motion) else {
            return Wait::None;
        };
        let wait = if asked.is_finite() && asked >= NEXT_FRAME_BELOW {
            asked
        } else {
            0.0
        };
        self.due = Some(now + wait.max(1.0 / MAX_RATE));
        self.asked = wait.max(1.0 / MAX_RATE);
        if !c.run() {
            self.held = true;
            return Wait::None;
        }
        self.since = Some(now);
        if wait >= TIMER_FROM {
            Wait::Timer(wait)
        } else {
            Wait::Frame
        }
    }

    /// The timer, or a display frame, came round at `now`.
    pub fn fire(&mut self, now: f64, c: Conditions) -> Fire {
        let Some(due) = self.due else {
            return Fire::Idle;
        };
        if self.held {
            return Fire::Hold;
        }
        if !c.run() {
            self.held = true;
            self.since = None;
            return Fire::Hold;
        }
        if now + SLACK < due {
            Fire::NotYet
        } else {
            Fire::Draw
        }
    }

    /// What the window is doing changed to `c`.
    pub fn conditions(&mut self, c: Conditions) -> Change {
        if self.due.is_none() {
            return Change::Nothing;
        }
        match (self.held, c.run()) {
            // The wait ends: one frame with `dt` 0, and it carries on.
            (true, true) => {
                self.held = false;
                self.since = None;
                Change::Draw
            }
            (false, false) => {
                self.held = true;
                self.since = None;
                Change::Disarm
            }
            _ => Change::Nothing,
        }
    }

    /// Forgets everything (the theme was unloaded or reloaded).
    pub fn reset(&mut self) {
        *self = Clock::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: Conditions = Conditions {
        mapped: true,
        suspended: false,
        motion: true,
    };

    #[test]
    fn nil_leaves_nothing_armed() {
        let mut c = Clock::new();
        let nothing = Timing {
            time: 0.0,
            dt: 0.0,
            play: 0.0,
            play_dt: 0.0,
        };
        assert_eq!(c.begin(10.0, RUN), nothing);
        assert_eq!(c.end(10.0, None, RUN), Wait::None);
        assert!(!c.pending());
        assert_eq!(c.fire(11.0, RUN), Fire::Idle);
        assert_eq!(c.conditions(RUN), Change::Nothing);
        // A later frame (an event, say) is told no time has passed.
        assert_eq!(c.begin(20.0, RUN), nothing);
    }

    #[test]
    fn zero_is_the_next_frame_at_most_120_a_second() {
        let mut c = Clock::new();
        c.begin(0.0, RUN);
        assert_eq!(c.end(0.0, Some(0.0), RUN), Wait::Frame);
        // A 240 Hz display: every second frame draws.
        assert_eq!(c.fire(1.0 / 240.0, RUN), Fire::NotYet);
        assert_eq!(c.fire(2.0 / 240.0, RUN), Fire::Draw);
        let t = c.begin(2.0 / 240.0, RUN);
        assert!((t.dt - 2.0 / 240.0).abs() < 1e-12 && t.time == t.dt);
        // Below 1/60 is 0; a 60 Hz display draws every frame.
        assert_eq!(c.end(1.0, Some(0.01), RUN), Wait::Frame);
        assert_eq!(c.fire(1.0 + 1.0 / 60.0, RUN), Fire::Draw);
        // Nonsense is the next frame too.
        assert_eq!(c.end(2.0, Some(-3.0), RUN), Wait::Frame);
        assert_eq!(c.end(2.0, Some(f64::NAN), RUN), Wait::Frame);
    }

    #[test]
    fn seconds_use_the_frame_clock_below_a_thirtieth_and_a_timer_from_it() {
        let mut c = Clock::new();
        c.begin(0.0, RUN);
        assert_eq!(c.end(0.0, Some(1.0 / 50.0), RUN), Wait::Frame);
        assert_eq!(c.fire(1.0 / 120.0, RUN), Fire::NotYet);
        assert_eq!(c.fire(1.0 / 50.0, RUN), Fire::Draw);
        assert_eq!(c.end(1.0, Some(1.0 / 30.0), RUN), Wait::Timer(1.0 / 30.0));
        assert_eq!(c.end(1.0, Some(0.066), RUN), Wait::Timer(0.066));
        assert_eq!(c.fire(1.066, RUN), Fire::Draw);
        assert_eq!(c.end(2.0, Some(1.0e9), RUN), Wait::Timer(1.0e9));
    }

    #[test]
    fn dt_is_the_time_since_a_frame_that_asked_for_another_and_is_capped() {
        let mut c = Clock::new();
        c.begin(5.0, RUN);
        c.end(5.0, Some(1.0), RUN);
        // An event redraws the layer in the middle of its wait: the time
        // since the last frame, whatever caused this one.
        let t = c.begin(5.2, RUN);
        assert!((t.dt - 0.2).abs() < 1e-9 && t.play_dt == t.dt);
        c.end(5.2, Some(1.0), RUN);
        // A stall: never more than a quarter of a second. The animation
        // clock moves on the second asked for, no more.
        let t = c.begin(9.0, RUN);
        assert_eq!((t.dt, t.play_dt), (MAX_DT, 1.0));
        assert!((t.time - 0.45).abs() < 1e-9);
        assert!((t.play - 1.2).abs() < 1e-9);
        // After a frame that asked for the next one, a stall moves both
        // on a quarter of a second.
        c.end(9.0, Some(0.0), RUN);
        let t = c.begin(13.0, RUN);
        assert_eq!((t.dt, t.play_dt), (MAX_DT, MAX_DT));
        assert!((t.time - 0.7).abs() < 1e-9 && (t.play - 1.45).abs() < 1e-9);
        // The frame asked for no other: time stands still after it.
        c.end(13.0, None, RUN);
        let t = c.begin(16.0, RUN);
        assert_eq!((t.dt, t.play_dt), (0.0, 0.0));
        assert!((c.time() - 0.7).abs() < 1e-9 && (c.play() - 1.45).abs() < 1e-9);
    }

    #[test]
    fn the_animation_clock_is_the_layers_time_while_the_waits_are_short() {
        // Frames a sixtieth of a second apart, waits of a tenth, a stall
        // after the next frame was asked for: 0.3's clock, both ways.
        let mut c = Clock::new();
        let mut now = 3.0;
        for (i, again) in [0.0, 0.1, 0.25, 0.0, 1.0 / 30.0, 0.0].iter().enumerate() {
            let t = c.begin(now, RUN);
            assert_eq!((t.time, t.dt), (t.play, t.play_dt), "frame {i}");
            c.end(now, Some(*again), RUN);
            now += if i == 3 { 2.0 } else { again.max(1.0 / 60.0) };
        }
    }

    #[test]
    fn the_wake_an_animations_long_frame_asked_for_moves_its_clock_on_to_it() {
        // The coordinator's ruling 4, round 23: two frames, of 20 s and
        // 0.1 s, played on the layer's animation clock as the draw call
        // plays them (the frame at the time and a hair, the wait to the
        // next), with `frame.dt` held to a quarter of a second as in 0.3.
        use crate::draw::EARLY;
        let line = gmnb_media::Timeline::of_delays(gmnb_media::Format::Gif, 1, 1, &[20.0, 0.1]);
        let mut c = Clock::new();
        let mut now = 0.0;
        let mut shown = Vec::new();
        let mut time = 0.0;
        for _ in 0..5 {
            let t = c.begin(now, RUN);
            assert!(t.dt <= MAX_DT, "{t:?}");
            time += t.dt;
            assert!((t.time - time).abs() < 1e-9, "{t:?}");
            let frame = line.frame_at(t.play + EARLY, true);
            shown.push((frame, now, t.play));
            let due = line.due_after(frame, t.play);
            let Wait::Timer(wait) = c.end(now, due, RUN) else {
                panic!("{due:?}")
            };
            now += wait;
            assert_eq!(c.fire(now, RUN), Fire::Draw);
        }
        let frames: Vec<u32> = shown.iter().map(|s| s.0).collect();
        assert_eq!(frames, [0, 1, 0, 1, 0], "{shown:?}");
        assert!((shown[1].1 - 20.0).abs() < 1e-9 && (shown[4].1 - 40.2).abs() < 1e-9);
        assert!((shown[1].2 - 20.0).abs() < 1e-9 && (shown[4].2 - 40.2).abs() < 1e-9);
        // `frame.time`: a quarter of a second for each of the two long
        // waits, a tenth for each short one.
        assert!((c.time() - 0.7).abs() < 1e-9, "{}", c.time());
        // An event in the middle of the long frame: the animation clock
        // the time it has been, `frame.dt` a quarter of a second, and the
        // wake still comes at the frame's end.
        let mut c = Clock::new();
        c.begin(0.0, RUN);
        c.end(0.0, line.due_after(0, 0.0), RUN);
        let t = c.begin(5.0, RUN);
        assert_eq!((t.dt, t.play), (MAX_DT, 5.0));
        assert_eq!(line.frame_at(t.play + EARLY, true), 0);
        assert_eq!(
            c.end(5.0, line.due_after(0, t.play), RUN),
            Wait::Timer(15.0)
        );
        let t = c.begin(20.0, RUN);
        assert_eq!((t.dt, t.play, t.time), (MAX_DT, 20.0, 0.5));
        assert_eq!(line.frame_at(t.play + EARLY, true), 1);
    }

    #[test]
    fn a_fifty_a_second_animation_shows_every_frame_on_a_sixty_hertz_display() {
        // Five frames of 20 ms, drawn on the layer's clock as the draw call
        // draws them, the layer woken by the display's frames 60 times a
        // second and drawn for nothing else. (Its waits raised to 20 ms,
        // it showed 0, 1, 3 of each pass and never 2 or 4.)
        use crate::draw::on_layer_clock;
        let line = gmnb_media::Timeline::of_delays(gmnb_media::Format::Gif, 1, 1, &[0.02; 5]);
        let at = |tick: u32| f64::from(tick) / 60.0;
        let mut c = Clock::new();
        let mut tick = 0;
        let mut shown = Vec::new();
        while shown.len() < 25 {
            let t = c.begin(at(tick), RUN);
            assert!((t.play - at(tick)).abs() < 1e-9, "{t:?} at {tick}");
            let (frame, due) = on_layer_clock(&line, t.play);
            shown.push(frame);
            assert_eq!(c.end(at(tick), due, RUN), Wait::Frame, "{due:?}");
            // The display's frames, until one is due.
            tick += 1;
            while c.fire(at(tick), RUN) != Fire::Draw {
                tick += 1;
                assert!(tick < 1000, "{shown:?}");
            }
        }
        assert_eq!(shown, [0, 1, 2, 3, 4].repeat(5));
        // Five passes of a tenth of a second, six display frames each: the
        // first frame at the first of them, the others at the third to the
        // sixth. The next pass is due at the thirtieth.
        assert_eq!(tick, 30);
    }

    #[test]
    fn a_layer_left_alone_goes_on_moving() {
        // Ten minutes in which nothing happens but the layer's own
        // frames: a slow drift on a timer, and a layer drawn at each of a
        // 60 Hz display's frames. (Until 0.5 both stopped after 45 s.)
        let mut c = Clock::new();
        let mut now = 0.0;
        while now < 600.0 {
            c.begin(now, RUN);
            assert_eq!(c.end(now, Some(2.0), RUN), Wait::Timer(2.0), "at {now}");
            now += 2.0;
            assert_eq!(c.fire(now, RUN), Fire::Draw, "at {now}");
        }
        let mut c = Clock::new();
        for tick in 0..36_000 {
            let now = f64::from(tick) / 60.0;
            assert!(tick == 0 || c.fire(now, RUN) == Fire::Draw, "at {now}");
            c.begin(now, RUN);
            assert_eq!(c.end(now, Some(0.0), RUN), Wait::Frame, "at {now}");
        }
        assert!((c.time() - 35_999.0 / 60.0).abs() < 1e-6, "{}", c.time());
    }

    #[test]
    fn a_window_nobody_sees_holds_the_request_and_being_seen_draws_once_with_no_dt() {
        let hidden = Conditions {
            suspended: true,
            ..RUN
        };
        for (again, wait) in [(0.066, Wait::Timer(0.066)), (0.0, Wait::Frame)] {
            let mut c = Clock::new();
            c.begin(0.0, RUN);
            assert_eq!(c.end(0.0, Some(again), RUN), wait);
            assert_eq!(c.conditions(hidden), Change::Disarm);
            assert!(c.held());
            // It stays disarmed however often it is asked.
            assert_eq!(c.fire(46.0, hidden), Fire::Hold);
            assert_eq!(c.conditions(hidden), Change::Nothing);
            // A frame drawn meanwhile (a resize) is told no time passes,
            // and its request waits too.
            assert_eq!(c.begin(50.0, hidden).dt, 0.0);
            assert_eq!(c.end(50.0, Some(again), hidden), Wait::None);
            assert!(c.held());
            // It is seen again: one frame with dt 0, and it carries on.
            assert_eq!(c.conditions(RUN), Change::Draw);
            assert_eq!(c.conditions(RUN), Change::Nothing);
            let t = c.begin(3600.0, RUN);
            assert_eq!((t.dt, t.play_dt, t.time), (0.0, 0.0, 0.0));
            assert_eq!(c.end(3600.0, Some(again), RUN), wait);
            assert!((c.begin(3600.066, RUN).dt - 0.066).abs() < 1e-9);
        }
    }

    #[test]
    fn frames_held_back_without_a_word_wake_a_drift_once_and_come_back_a_quarter_second_on() {
        // sway and weston say nothing of a window covered, on another
        // workspace or on a display asleep: they send it no frames. A
        // drift's timer comes round once, asking for a frame that isn't
        // painted, and nothing is armed after it.
        let mut c = Clock::new();
        c.begin(0.0, RUN);
        assert_eq!(c.end(0.0, Some(2.0), RUN), Wait::Timer(2.0));
        assert_eq!(c.fire(2.0, RUN), Fire::Draw);
        // An hour on that frame is painted: a stall's `dt`, the most there
        // is, and its animations on by the wait it asked for.
        let t = c.begin(3600.0, RUN);
        assert_eq!((t.dt, t.play_dt), (MAX_DT, 2.0));
        assert_eq!(c.end(3600.0, Some(2.0), RUN), Wait::Timer(2.0));
        // A layer drawn at every frame is asked at the first one there is.
        let mut c = Clock::new();
        c.begin(0.0, RUN);
        assert_eq!(c.end(0.0, Some(0.0), RUN), Wait::Frame);
        assert_eq!(c.fire(3600.0, RUN), Fire::Draw);
        let t = c.begin(3600.0, RUN);
        assert_eq!((t.dt, t.play_dt), (MAX_DT, MAX_DT));
        assert_eq!(c.end(3600.0, Some(0.0), RUN), Wait::Frame);
        assert!((c.begin(3600.0 + 1.0 / 60.0, RUN).dt - 1.0 / 60.0).abs() < 1e-9);
    }

    #[test]
    fn a_frame_a_second_moves_a_layer_a_quarter_second_each_and_then_as_before() {
        // niri says nothing of a hidden window either, and sends it about
        // one frame a second. Ten of those, then a 60 Hz display's again: a
        // layer drawn at every frame, and one that waits an eighth of a
        // second.
        for again in [0.0, 0.125] {
            let mut c = Clock::new();
            c.begin(0.0, RUN);
            c.end(0.0, Some(again), RUN);
            for tick in 1..=10 {
                let now = f64::from(tick);
                assert_eq!(c.fire(now, RUN), Fire::Draw, "at {now}");
                let t = c.begin(now, RUN);
                assert_eq!((t.dt, t.play_dt), (MAX_DT, MAX_DT), "at {now}");
                c.end(now, Some(again), RUN);
            }
            let mut last = 10.0;
            for frame in 1..=60 {
                let now = 10.0 + f64::from(frame) / 60.0;
                if c.fire(now, RUN) == Fire::Draw {
                    assert!((c.begin(now, RUN).dt - (now - last)).abs() < 1e-9);
                    c.end(now, Some(again), RUN);
                    last = now;
                }
            }
            assert!((c.time() - (10.0 * MAX_DT + last - 10.0)).abs() < 1e-9);
            assert!(last > 10.8, "{last}");
        }
    }

    #[test]
    fn an_unmapped_or_unseen_window_disarms() {
        for off in [
            Conditions {
                mapped: false,
                ..RUN
            },
            Conditions {
                suspended: true,
                ..RUN
            },
        ] {
            let mut c = Clock::new();
            c.begin(0.0, RUN);
            assert_eq!(c.end(0.0, Some(0.0), RUN), Wait::Frame);
            assert_eq!(c.conditions(off), Change::Disarm);
            assert_eq!(c.conditions(off), Change::Nothing);
            assert_eq!(c.fire(1.0, off), Fire::Hold);
            assert_eq!(c.conditions(RUN), Change::Draw);
            assert_eq!(c.begin(9.0, RUN).dt, 0.0);
            // A frame that asks while the window is away waits at once.
            assert_eq!(c.end(9.0, Some(0.0), off), Wait::None);
            assert!(c.held());
        }
    }

    #[test]
    fn reduced_motion_ignores_requests_and_stops_time() {
        let still = Conditions {
            motion: false,
            ..RUN
        };
        let mut c = Clock::new();
        assert_eq!(c.begin(0.0, still).dt, 0.0);
        assert_eq!(c.end(0.0, Some(0.0), still), Wait::None);
        assert!(!c.pending());
        assert_eq!(c.conditions(RUN), Change::Nothing);
        // Motion going away in the middle of an animation.
        c.begin(1.0, RUN);
        c.end(1.0, Some(0.0), RUN);
        assert_eq!(c.conditions(still), Change::Disarm);
        assert_eq!(c.begin(1.5, still).dt, 0.0);
        assert_eq!(c.end(1.5, Some(0.0), still), Wait::None);
        assert!(!c.pending());
        // Motion again: time goes on from where it stood, and an animation
        // from its first frame, which the still picture showed.
        c.begin(2.0, RUN);
        c.end(2.0, Some(0.2), RUN);
        c.begin(2.2, RUN);
        let before = c.end(2.2, Some(0.2), RUN);
        assert_eq!(before, Wait::Timer(0.2));
        let stood = c.begin(2.3, still);
        assert_eq!((stood.dt, stood.play), (0.0, 0.0));
        c.end(2.3, Some(0.2), still);
        let t = c.begin(9.0, RUN);
        assert_eq!((t.time, t.dt, t.play), (stood.time, 0.0, 0.0));
    }
}
