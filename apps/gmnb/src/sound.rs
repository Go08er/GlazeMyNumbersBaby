//! Theme sounds in the app (docs/theming-media.md, "Which sound for which
//! event", "When sounds play, and when they don't").
//!
//! [`Voice`] is the app's one sound engine and what it knows of the theme
//! loaded: the theme's sounds (a [`Bank`]) and who chooses among them (a
//! [`Resolver`]). It hears each event the layers are told of, in window
//! coordinates (under reduced motion too), and turns it into plays. It is
//! plain data: the hub (`crate::theme::Hub`) holds it and says when the
//! window is in use; the tests below drive it without a window.
//!
//! **Nothing exists in the base look.** The engine makes its thread, and
//! connects to the sound server, only when a theme with sounds (or a
//! `sound` function) is loaded while *Theme sounds* is on and the desktop
//! allows event sounds. The base look, a theme without sounds, the switch
//! off or the desktop's event sounds off: no thread, no socket.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gmnb_sound::{
    Bank, EventName, Play, Played, Resolver, Settings, Sink, SoundEngine, Stats, Status,
};
use gmnb_theme::events::{Event, EventKind};
use gmnb_theme::sound::{answers, decide};
use gmnb_theme::theme::Theme;
use gmnb_theme::{Ctx, Note};

/// The least time the window has been on screen before anything sounds:
/// nothing sounds while the app starts or restores what it was showing.
pub const SETTLING: Duration = Duration::from_millis(500);

/// What a theme with sounds holds while it is loaded.
struct Loaded {
    /// Its name, for Settings.
    name: String,
    bank: Bank,
    resolver: Resolver,
    /// The sounds it had made the last time the engine was told: a
    /// `sound` function may make more.
    declared: usize,
}

/// Why an event made no sound, or what it played.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// Sound does not answer it: not a press, result, error, mode or
    /// option, or operated through the accessibility interface.
    NotAnswered,
    /// No theme with sounds, sound switched off, or no sound system.
    Silent(&'static str),
    /// The theme's `sound` said `false`, or its table has nothing (or
    /// `false`) for the event.
    Nothing(Option<EventName>),
    /// The same name sounded less than 30 ms ago.
    TooSoon(Option<EventName>),
    /// These plays, and what the engine made of each.
    Played(Option<EventName>, Vec<(Play, Played)>),
}

/// What the theme's `sound` function did for one event, besides what it
/// chose.
#[derive(Debug, Default, PartialEq)]
pub struct Asked {
    /// It failed: why.
    pub failed: Option<String>,
}

/// The app's theme sounds.
pub struct Voice {
    engine: SoundEngine,
    /// The theme loaded, if it has sounds (or a `sound` function).
    loaded: Option<Loaded>,
    /// Settings' switch, and the desktop's event sounds.
    switch: bool,
    desktop: bool,
    /// Sound is off for this run whatever Settings says
    /// (`GMNB_SOUND=0`), or for a screenshot.
    run_off: Option<&'static str>,
    seed: u32,
}

impl Voice {
    /// Creates nothing: no thread, no socket.
    pub fn new(settings: Settings, switch: bool, desktop: bool) -> Voice {
        // The tests never reach the session's sound server: they name a
        // socket of their own, or the null sink.
        #[cfg(test)]
        assert_ne!(
            settings.sink,
            Sink::Session,
            "a test asked for the session's sound server"
        );
        let run_off = (settings.sink == Sink::Off).then_some("GMNB_SOUND=0");
        let settings = Settings {
            enabled: switch && desktop,
            ..settings
        };
        Voice {
            engine: SoundEngine::new(settings),
            loaded: None,
            switch,
            desktop,
            run_off,
            seed: seed(),
        }
    }

    /// Off for this run for another reason than `GMNB_SOUND=0` (a
    /// screenshot): what Settings shows is what it would be.
    pub fn quiet_run(mut self) -> Voice {
        self.run_off = None;
        self
    }

    /// The theme was loaded (`None`: the base look, or it was unloaded).
    /// What was loaded before is let go: what is sounding fades out. A
    /// theme with sounds is handed to the engine, which renders them on
    /// its thread (and connects to the sound server) if sound is on.
    ///
    /// Returns what the theme's author should know of its sounds so far.
    pub fn load(&mut self, theme: Option<&Theme>) -> Vec<Note> {
        self.loaded = None;
        let Some(theme) = theme else {
            self.engine.unload();
            return Vec::new();
        };
        let notes = theme.take_sound_notes();
        let sounds = theme.sounds();
        if !sounds.any() {
            self.engine.unload();
            return notes;
        }
        let bank = self.engine.load(&sounds);
        self.seed = self.seed.wrapping_mul(0x9e37_79b9).wrapping_add(1) | 1;
        self.loaded = Some(Loaded {
            name: theme.def.meta.name.clone(),
            bank,
            resolver: Resolver::new(sounds.table, self.seed),
            declared: sounds.sounds.len(),
        });
        notes
    }

    /// The sounds the theme made since it was handed over (in a hook: its
    /// `style`, an action, a draw) are handed to the engine now, to be made
    /// before an event asks for one (the Gemini review, item 2: they reached
    /// it at the first event that asked, after it was decided, and that
    /// event found them not made; as in 0.3).
    ///
    /// A theme that had no sound as it was handed over gets its bank at its
    /// first (Astra's fifth review, item 5: a theme that is its module
    /// alone, whose `sounds` named a sound its `style` made, had none, and
    /// stayed silent): `Some` with what its sounds noted then, and what
    /// listens is to be asked again ([`Voice::listening`]).
    pub fn sync(&mut self, theme: &Theme) -> Option<Vec<Note>> {
        let declared = theme.sounds_declared();
        let Some(loaded) = self.loaded.as_mut() else {
            return (declared > 0).then(|| self.load(Some(theme)));
        };
        if declared > loaded.declared {
            self.engine.extend(&loaded.bank, &theme.sounds().sounds);
            loaded.declared = declared;
        }
        None
    }

    /// Whether events are wanted: a theme with sounds is loaded and sound
    /// is on.
    pub fn listening(&self) -> bool {
        self.loaded.is_some() && self.engine.is_enabled() && self.run_off.is_none()
    }

    /// Settings' switch.
    pub fn set_switch(&mut self, on: bool) {
        self.switch = on;
        self.engine.set_enabled(self.switch && self.desktop);
    }

    pub fn switch(&self) -> bool {
        self.switch
    }

    /// The desktop's event sounds (`gtk-enable-event-sounds`).
    pub fn set_desktop(&mut self, on: bool) {
        self.desktop = on;
        self.engine.set_enabled(self.switch && self.desktop);
    }

    /// The Settings volume, 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        self.engine.set_volume(volume);
    }

    /// One event, in window coordinates, from a window `width` wide, at
    /// `now`: what it plays (docs/theming-media.md, "Which sound for which event"). The caller has
    /// checked that the window is in use and has been on screen for
    /// [`SETTLING`].
    pub fn hear(
        &mut self,
        theme: Option<&Theme>,
        ctx: &Ctx,
        event: &Event,
        width: f32,
        now: Instant,
    ) -> (Heard, Asked) {
        self.answer(theme, ctx, event, width, Some(now))
    }

    /// Settings' volume was let go: what `press` (a click on the Standard
    /// keypad's 5, in window coordinates, from a window `width` wide)
    /// plays, decided as [`Voice::hear`] decides it, the theme's `sound`
    /// first. (It played the table's `digit` alone: a theme that plays its
    /// keys from `sound` previewed silence, or the table's fallback.) The
    /// 30 ms rule isn't asked: it is no event, and no other is held back by
    /// it.
    pub fn preview(
        &mut self,
        theme: Option<&Theme>,
        ctx: &Ctx,
        press: &Event,
        width: f32,
    ) -> (Heard, Asked) {
        self.answer(theme, ctx, press, width, None)
    }

    /// What `event` plays, and the 30 ms rule at `now` if it is an event.
    fn answer(
        &mut self,
        theme: Option<&Theme>,
        ctx: &Ctx,
        event: &Event,
        width: f32,
        now: Option<Instant>,
    ) -> (Heard, Asked) {
        let mut asked = Asked::default();
        if !answers(event) {
            return (Heard::NotAnswered, asked);
        }
        let (Some(loaded), Some(theme)) = (self.loaded.as_mut(), theme) else {
            return (Heard::Silent("the theme has no sounds"), asked);
        };
        if self.run_off.is_some() || !self.engine.is_enabled() {
            return (Heard::Silent("sound is off"), asked);
        }
        if !self.engine.available() {
            return (Heard::Silent("no sound system"), asked);
        }
        // The theme's own choice first, then its table.
        let decided = decide(theme, &mut loaded.resolver, event, width, ctx);
        asked.failed = decided.failed.as_ref().map(ToString::to_string);
        // A sound it made just now joins the bank (it plays once it is
        // rendered: this time it may not).
        let declared = theme.sounds_declared();
        if declared > loaded.declared {
            self.engine.extend(&loaded.bank, &theme.sounds().sounds);
            loaded.declared = declared;
        }
        let (name, plays) = (decided.name, decided.plays);
        if plays.is_empty() {
            return (Heard::Nothing(name), asked);
        }
        if let Some(now) = now
            && loaded.resolver.too_soon(name, now)
        {
            return (Heard::TooSoon(name), asked);
        }
        let played = plays
            .into_iter()
            .map(|p| (p, self.engine.play(&loaded.bank, p.sound, p.params)))
            .collect();
        (Heard::Played(name, played), asked)
    }

    /// What Settings says under *Theme sounds*.
    pub fn subtitle(&self) -> String {
        if let Some(why) = self.run_off {
            return format!("Turned off for this run ({why})");
        }
        if !self.desktop {
            return "Turned off by the desktop's sound settings".into();
        }
        let Some(loaded) = &self.loaded else {
            return "This theme has no sounds".into();
        };
        if self.engine.status() == Status::Unavailable {
            return "No sound system found".into();
        }
        format!("‘{}’ has sounds", loaded.name)
    }

    /// What the engine has done (`GMNB_THEME_STATS`, the tests).
    pub fn stats(&self) -> Stats {
        self.engine.stats()
    }

    pub fn status(&self) -> Status {
        self.engine.status()
    }

    /// Whether the engine's thread exists.
    pub fn has_thread(&self) -> bool {
        self.engine.has_thread()
    }

    /// What the engine found wrong with the theme's sounds as it made
    /// them, since the last call.
    pub fn take_notes(&self) -> Vec<Note> {
        let Some(loaded) = &self.loaded else {
            return Vec::new();
        };
        loaded
            .bank
            .take_notes()
            .into_iter()
            .map(|(id, message)| Note {
                path: format!("sound[{}]", id.0),
                message,
            })
            .collect()
    }
}

/// A seed for the theme's random choices.
fn seed() -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    nanos ^ std::process::id().rotate_left(16) | 1
}

/// The engine's settings, as the app makes them: the session's sound
/// server, unless the environment says otherwise (`GMNB_SOUND=0` or
/// `null`, `GMNB_SOUND_DUMP`); nothing under `GMNB_SCREENSHOT`. Each
/// change of the engine's state is told to the hub, on the main thread
/// (Settings follows it).
pub fn engine_settings(volume: f32) -> Settings {
    let mut settings = Settings::from_env(true, volume);
    if std::env::var_os("GMNB_SCREENSHOT").is_some() {
        settings.sink = Sink::Off;
    }
    settings.on_status = Some(Arc::new(|_| {
        // From the sound thread: once per change of state, never at rest.
        gtk::glib::MainContext::default().invoke(|| {
            if let Some(hub) = crate::theme::Hub::current() {
                hub.sound_changed();
            }
        });
    }));
    settings
}

/// `GMNB_SOUND_TRACE`: a line on stderr for each event sound hears.
pub fn trace_line(event: &Event, heard: &Heard, asked: &Asked, took: Duration) -> String {
    let mut what = event.kind.name().to_string();
    if let Some(via) = event.via {
        what = format!("{what} ({})", via.name());
    }
    if let Some(cause) = event.cause {
        what = format!("{what} after {}", cause.name());
    }
    if event.kind == EventKind::Press
        && let Some((id, _)) = event.key
    {
        what = format!("{what} key {}", id.map_or("-".into(), |id| id.to_string()));
    }
    let name = |n: &Option<EventName>| n.map_or("-", EventName::name);
    let outcome = match heard {
        Heard::NotAnswered => "not answered".to_string(),
        Heard::Silent(why) => format!("silent: {why}"),
        Heard::Nothing(n) => format!("{}: nothing", name(n)),
        Heard::TooSoon(n) => format!("{}: too soon", name(n)),
        Heard::Played(n, plays) => {
            let plays: Vec<String> = plays
                .iter()
                .map(|(p, played)| {
                    let q = p.params;
                    format!(
                        "#{} volume {:.2} rate {:.3} pan {:.2} delay {:.2} {played:?}",
                        p.sound.0, q.volume, q.rate, q.pan, q.delay
                    )
                })
                .collect();
            format!("{}: {}", name(n), plays.join(", "))
        }
    };
    let failed = asked
        .failed
        .as_ref()
        .map_or(String::new(), |e| format!(" (sound() failed: {e})"));
    format!(
        "sound: {what}: {outcome}{failed} [{:.3} ms]",
        took.as_secs_f64() * 1e3
    )
}
