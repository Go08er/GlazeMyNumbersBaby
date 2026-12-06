//! Renders a theme's sounds to WAV files, to listen to, to look at in an
//! editor and to measure (`tools/theming/sound_check.py`) without running
//! the app. Nothing is played: no sound server is contacted and no thread
//! is started.
//!
//!     cargo run -p gmnb-sound --example render -- <theme folder | theme.luau> <out folder>
//!
//! Written to the out folder:
//!
//! - every sound the theme makes, named as `GMNB_SOUND_DUMP` names them
//!   (`03-<hash>.wav`: its order, and a hash of its recipe or file name),
//!   those its `style` and its `sound` function make as they run too: each
//!   joins the sounds after the hook that made it, as it joins the app's
//!   ([`Bank`]), so the take that made it plays it no more than the app's
//!   event does. `style` runs where the app runs it ([`Styler`]): as the
//!   theme is loaded, and for each `ctx` an option's value gives;
//! - for every event the app has a name for, `event-<name>.wav`: eight of
//!   that event in a row, as the mixer would play them, on the keys or
//!   buttons that make it in turn, each with its own number and where the
//!   app's new window has it ([`stand_in::controls_named`]: the Standard
//!   page's, and for `toggle` and `button` the Scientific page's 2nd and
//!   F-E). Each is decided as the app decides it: by the theme's `sound`
//!   function if it has one and answers, else by its `sounds` table. This
//!   is where `pick`, a `rate` range or `pan = "position"` can be heard. A
//!   result or an error comes after the equals key, which the function is
//!   told of first;
//! - if the theme has a `sound` function, `option-<id>-<value>.wav` for
//!   every value of each of its choices and toggles that the function
//!   plays something for (a value that can't be part of a file's name is
//!   percent-encoded there: [`option_files`]), each with the theme's other
//!   options at their defaults, as a user changing that one option in a
//!   fresh profile hears it;
//! - `typing.wav`: twenty presses at eight a second on the Standard
//!   keypad's keys (fifteen number keys, four operators and the equals
//!   key, with the results the app reports after an operator and after
//!   equals);
//! - `index.txt`: what is what, and anything the theme's author should
//!   know; `index.tsv`: the same list for a program (the files, what each
//!   is, and the frame at which each take starts).
//!
//! Of the theme's hooks it runs only `style` and `sound`, as the app runs
//! them: a sound made, or state set, only in another (`draw`, `visible`,
//! `preview`, an action) isn't in these files. Such a theme is best heard
//! in the app, with `GMNB_SOUND_DUMP`. The theme is loaded once for the
//! whole render, so what it remembers between calls carries from one file
//! to the next, as within one session of the app.
//!
//! A theme that goes past one of the two limits (docs/theming.md, "The
//! two limits") as it is loaded, or in its `style` or its `sound`, stops
//! the render there ([`on`]): the app switches such a theme off at that
//! point and plays none of its sounds. The files written before it are
//! kept; `index.txt` and `index.tsv` aren't written, and an earlier
//! render's, in the same folder, are removed as it begins. An ordinary
//! error in a hook stops nothing: it is noted, and the render goes on, as
//! the app goes on.
//!
//! Everything is mixed at full volume (the app's Volume setting at 100%);
//! in the app the default is 50%, which is 12 dB quieter. An event's
//! takes never overlap: each starts once the one before has ended. (In
//! `typing.wav` they do, as the presses come.)

#[path = "support/stand_in.rs"]
mod stand_in;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use gmnb_sound::{
    EventName, Mixer, Pan, Pick, Play, Slot, SoundSource, Varied, dump_name, prepare_all, wav,
};
use gmnb_theme::events::{Cause, EventKind, KeyKind, Page};
use gmnb_theme::theme::{OptionDef, OptionKind, Source, Theme};
use gmnb_theme::{Ctx, OptionValue, ThemeError};
use stand_in::{By, StandIn};

/// How many of an event are played in its file, and how far apart at
/// least.
const TAKES: usize = 8;
const GAP_SECONDS: f64 = 0.28;
/// The silence between the end of one take and the start of the next, at
/// least.
const REST_SECONDS: f64 = 0.1;
/// Frames mixed at a time: a take starts on a multiple of this.
const BLOCK: usize = 64;
/// `typing.wav`: how many presses, and how many a second.
const TYPING_PRESSES: usize = 20;
const TYPING_RATE: f64 = 8.0;

const RATE: f64 = 48_000.0;

/// The events the app has a name for.
const EVENTS: [EventName; 12] = [
    EventName::Digit,
    EventName::Operator,
    EventName::Func,
    EventName::Equals,
    EventName::Toggle,
    EventName::Clear,
    EventName::Backspace,
    EventName::Memory,
    EventName::Button,
    EventName::Result,
    EventName::Error,
    EventName::Mode,
];

type Sounds = [Option<Arc<[i16]>>];

fn describe(source: &SoundSource) -> String {
    match source {
        SoundSource::Silent => "silent (it was asked for wrongly)".into(),
        SoundSource::Synth(r) => format!(
            "recipe: {} layer(s), {} effect(s), gain {}",
            r.layers.len(),
            r.effects.len(),
            r.gain
        ),
        SoundSource::File { name, gain, .. } => match gain {
            Some(gain) => format!("file {name}, gain {gain}"),
            None => format!("file {name}, as recorded"),
        },
    }
}

fn varied(v: Varied) -> String {
    match v {
        Varied::One(x) => x.to_string(),
        Varied::Range(low, high) => format!("{low} to {high}"),
    }
}

/// A number as short as it reads: three decimals at most.
fn short(x: f32) -> String {
    let text = format!("{x:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

/// Whether the theme is still on, after a call into its code: `Err`, what
/// the author is told, once a limit gone past (or an internal error) has
/// stopped it. GMNB then switches it off for the session and shows the
/// base look, so none of its sounds plays from there on, and the render
/// stops there too. `out`: where the files written until then are, if any
/// are. (A hook's ordinary error stops nothing: it is noted, as before.)
fn on(theme: &Theme, out: Option<&Path>) -> Result<(), String> {
    let Some(why) = theme.dead() else {
        return Ok(());
    };
    let mut told = match why {
        ThemeError::Limit { .. } => format!(
            "the theme was switched off: {why}. GMNB switches it off for the session there and \
             shows the base look, so none of its sounds plays"
        ),
        _ => format!(
            "the theme was unloaded: {why}. GMNB unloads it for the session there and shows \
             the base look, so none of its sounds plays"
        ),
    };
    if let Some(out) = out {
        let _ = write!(
            told,
            ". The files written to {} before it are kept; index.txt and index.tsv aren't \
             written",
            out.display()
        );
    }
    Err(told)
}

fn pcm<'a>(play: &Play, sounds: &'a Sounds) -> Option<&'a Arc<[i16]>> {
    sounds.get(play.sound.index()?)?.as_ref()
}

/// The theme's sounds as the app's bank has them: those it made as it was
/// loaded, then each one its `style` or its `sound` function makes, added
/// after the hook that made it, as the app adds it ([`Styler::run`],
/// [`Bank::take`]). Each is written to its own file as it is added.
struct Bank<'a> {
    out: &'a Path,
    /// By place (a `SoundId` less one): its samples, `None` if it plays
    /// nothing (refused, or silent).
    sounds: Vec<Option<Arc<[i16]>>>,
    /// index.txt's lines for them, and index.tsv's rows.
    lines: String,
    rows: String,
    bytes: usize,
    /// How long making them took.
    took: std::time::Duration,
    /// What the author should know of the sounds its hooks made.
    notes: Vec<String>,
}

impl Bank<'_> {
    /// Makes the sounds the theme has made since the last look, and
    /// writes each to its file. `by`: the hook that made them, and for what
    /// (`None`: the theme as it was loaded).
    fn make(&mut self, theme: &Theme, by: Option<&str>) -> Result<(), String> {
        if theme.sounds_declared() <= self.sounds.len() {
            return Ok(());
        }
        let all = theme.sounds().sounds;
        let from = self.sounds.len().min(all.len());
        if let Some(by) = by {
            let _ = writeln!(self.lines, "  made by {by}:");
        }
        let started = std::time::Instant::now();
        let made = prepare_all(&all[from..]);
        self.took += started.elapsed();
        for (i, (source, made)) in all[from..].iter().zip(made).enumerate() {
            let order = from + i + 1;
            let name = dump_name(order, source);
            match made {
                Ok(samples) => {
                    let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                    let _ = writeln!(
                        self.lines,
                        "  {name}  {:7.1} ms  peak {:5.1}%  {}",
                        samples.len() as f64 / 96.0,
                        f64::from(peak) / 327.67,
                        describe(source)
                    );
                    let path = self.out.join(&name);
                    wav::write(&path, &samples).map_err(|e| format!("{}: {e}", path.display()))?;
                    row(&mut self.rows, &name, "sound", &order.to_string(), "", &[]);
                    self.bytes += samples.len() * 2;
                    self.sounds
                        .push((samples.len() >= 2).then(|| samples.into()));
                }
                Err(why) => {
                    let _ = writeln!(
                        self.lines,
                        "  {order:2}  REFUSED: {why}  ({})",
                        describe(source)
                    );
                    self.sounds.push(None);
                }
            }
        }
        Ok(())
    }

    /// What a take plays, once the hooks it ran (`plays` is what its
    /// `sound` chose) are done: a sound they made joins the bank now, as in
    /// the app, where it is then rendered and plays from then on. So a play
    /// of a sound made during this take (one at `ready` or after, the
    /// bank's size before the take: by the `sound` function, or by the
    /// `style` an option's new value ran) is left out of it: in the app it
    /// isn't ready yet, and the event that made it misses it.
    fn take(
        &mut self,
        theme: &Theme,
        plays: Vec<Play>,
        ready: usize,
        take: &str,
    ) -> Result<Vec<Play>, String> {
        self.make(theme, Some(&format!("the sound function for {take}")))?;
        let made_now = |p: &Play| {
            p.sound
                .index()
                .is_some_and(|i| (ready..self.sounds.len()).contains(&i))
        };
        let (missed, plays): (Vec<Play>, Vec<Play>) = plays.into_iter().partition(made_now);
        if !missed.is_empty() {
            let mut ids: Vec<String> = missed.iter().map(|p| p.sound.0.to_string()).collect();
            ids.dedup();
            self.notes.push(format!(
                "{take}: sound {} left out: the theme made it for this event, and in the app a \
                 sound made in a hook plays once it is rendered, from the next event on",
                ids.join(", ")
            ));
        }
        Ok(plays)
    }
}

/// The theme's `style`, run where the app runs it before `sound` hears an
/// event (`Hub::apply`): with the `ctx` the app has then, as the theme is
/// loaded (once its sounds are banked) and whenever an option changes it.
/// As `Theme::style` does, it runs only for a `ctx` other than the last it
/// ran for without failing; what it set is there for `sound`, and a sound
/// it made joins the bank after it, as `Hub::restyle` hands it over. Its
/// result, the look, is no concern of the sounds.
struct Styler {
    last: Option<Ctx>,
    /// Its failures, as the app notes them.
    notes: Vec<String>,
}

impl Styler {
    /// Runs `style` for `ctx` if the theme's last style isn't for it, and
    /// banks what it made (`what`: for what it ran).
    fn run(&mut self, theme: &Theme, ctx: &Ctx, bank: &mut Bank, what: &str) -> Result<(), String> {
        if self.last.as_ref() == Some(ctx) {
            return Ok(());
        }
        let styled = theme.style_value(ctx);
        // Past a limit, nothing it made is banked: the app never plays it.
        on(theme, Some(bank.out))?;
        match styled {
            Ok(_) => self.last = Some(ctx.clone()),
            Err(e) => self.notes.push(format!("style(): {e}")),
        }
        bank.make(theme, Some(&format!("its style, {what}")))
    }
}

/// How long after its event a play ends, in frames.
fn ends(play: &Play, sounds: &Sounds) -> usize {
    let Some(pcm) = pcm(play, sounds) else {
        return 0;
    };
    let p = play.params.clamped();
    let frames = (pcm.len() / 2) as f64 / f64::from(p.rate);
    (f64::from(p.delay) * RATE + frames).ceil() as usize
}

fn blocks(frames: f64) -> usize {
    (frames / BLOCK as f64).ceil() as usize * BLOCK
}

/// What `takes` sound like through the mixer: each is the frame it starts
/// at (a multiple of `BLOCK`, in order) and what starts then. Mixed until
/// every take has started and the last sound has ended, however long that
/// is.
fn perform(takes: &[(usize, Vec<Play>)], sounds: &Sounds) -> Vec<i16> {
    let mut mixer = Mixer::new(1.0);
    let mut out = Vec::new();
    let mut block = [0i16; BLOCK * 2];
    let mut next = 0;
    while next < takes.len() || mixer.is_active() {
        while next < takes.len() && takes[next].0 <= out.len() / 2 {
            for play in &takes[next].1 {
                if let Some(pcm) = pcm(play, sounds) {
                    mixer.play(pcm.clone(), play.params);
                }
            }
            next += 1;
        }
        mixer.mix(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

/// Takes one after the other, each starting once the one before has
/// ended and rested, and not sooner than `GAP_SECONDS` after it.
fn in_a_row(takes: Vec<Vec<Play>>, sounds: &Sounds) -> Vec<(usize, Vec<Play>)> {
    let longest = takes
        .iter()
        .flatten()
        .map(|play| ends(play, sounds))
        .max()
        .unwrap_or(0);
    let gap = blocks((GAP_SECONDS * RATE).max(longest as f64 + REST_SECONDS * RATE));
    takes
        .into_iter()
        .enumerate()
        .map(|(i, plays)| (i * gap, plays))
        .collect()
}

fn plays_text(plays: &[Play]) -> String {
    let each: Vec<String> = plays
        .iter()
        .map(|p| {
            format!(
                "sound {} (volume {}, rate {}, pan {}, delay {} s)",
                p.sound.0,
                short(p.params.volume),
                short(p.params.rate),
                short(p.params.pan),
                short(p.params.delay)
            )
        })
        .collect();
    match each.len() {
        0 => "nothing".into(),
        _ => each.join(" + "),
    }
}

/// One line of `index.tsv`.
fn row(
    tsv: &mut String,
    file: &str,
    kind: &str,
    name: &str,
    by: &str,
    takes: &[(usize, Vec<Play>)],
) {
    let starts: Vec<String> = takes.iter().map(|(start, _)| start.to_string()).collect();
    let _ = writeln!(tsv, "{file}\t{kind}\t{name}\t{by}\t{}", starts.join(","));
}

/// The values of `option` its sound is rendered for: each choice's id, or
/// a toggle's two; none for an option of another kind.
fn preview_values(option: &OptionDef) -> Vec<OptionValue> {
    match &option.kind {
        OptionKind::Choice { choices, .. } => choices
            .iter()
            .map(|c| OptionValue::Text(c.id.clone()))
            .collect(),
        OptionKind::Toggle => vec![OptionValue::Bool(true), OptionValue::Bool(false)],
        _ => Vec::new(),
    }
}

fn value_text(value: &OptionValue) -> String {
    match value {
        OptionValue::Text(s) => s.clone(),
        OptionValue::Number(n) => n.to_string(),
        OptionValue::Bool(b) => b.to_string(),
    }
}

/// The file each value of `options` is rendered to, in the order of
/// [`preview_values`]: `option-<id>-<value>.wav`. An option's id is
/// letters, digits and `_`, but a choice's id is any text. One that can't
/// be part of a file's name as it is (it holds a `/` or a NUL) is
/// percent-encoded there (`%` as `%25`, `/` as `%2F`, NUL as `%00`);
/// every other value keeps its name as it is. Those are named first, and an
/// encoded value whose name another value has already is given `~2` (or
/// `~3`, …) before the `.wav`, so no two values write the same file. (The
/// same value listed twice has one file, as it always had.)
fn option_files(options: &[OptionDef]) -> Vec<Vec<String>> {
    let texts: Vec<(&str, Vec<String>)> = options
        .iter()
        .map(|o| {
            let texts = preview_values(o).iter().map(value_text).collect();
            (o.id.as_str(), texts)
        })
        .collect();
    let encode = |text: &str| -> Option<String> {
        if !text.contains(['/', '\0']) {
            return None;
        }
        let mut encoded = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '%' => encoded.push_str("%25"),
                '/' => encoded.push_str("%2F"),
                '\0' => encoded.push_str("%00"),
                c => encoded.push(c),
            }
        }
        Some(encoded)
    };
    let mut given: HashMap<(&str, &str), String> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    for (id, texts) in &texts {
        for text in texts.iter().filter(|t| encode(t).is_none()) {
            let file = format!("option-{id}-{text}.wav");
            taken.insert(file.clone());
            given.insert((id, text), file);
        }
    }
    for (id, texts) in &texts {
        for text in texts {
            let Some(encoded) = encode(text) else {
                continue;
            };
            if given.contains_key(&(*id, text.as_str())) {
                continue;
            }
            let mut file = format!("option-{id}-{encoded}.wav");
            let mut n = 1;
            while taken.contains(&file) {
                n += 1;
                file = format!("option-{id}-{encoded}~{n}.wav");
            }
            taken.insert(file.clone());
            given.insert((id, text), file);
        }
    }
    texts
        .iter()
        .map(|(id, texts)| {
            texts
                .iter()
                .map(|text| given[&(*id, text.as_str())].clone())
                .collect()
        })
        .collect()
}

/// Twenty presses as somebody types a sum, clicking the Standard keypad's
/// keys: what each plays, the results the app reports with them included.
fn typing(app: &mut StandIn, bank: &mut Bank) -> Result<Vec<Vec<Play>>, String> {
    // 12.5 × 4 + 37.99 − 800 ÷ 64 =   (The keys, by what they show.)
    const KEYS: [&str; TYPING_PRESSES] = [
        "1", "2", ".", "5", "×", "4", "+", "3", "7", ".", "9", "9", "−", "8", "0", "0", "÷", "6",
        "4", "=",
    ];
    let result = |cause| stand_in::outcome_after(EventKind::Result, Page::Calculator, cause);
    KEYS.iter()
        .enumerate()
        .map(|(i, label)| {
            let ready = bank.sounds.len();
            let key = stand_in::standard_key(label)
                .ok_or_else(|| format!("the Standard keypad has no key {label:?}"))?;
            let event = key.press();
            // The result each operator shows (the running total) and the
            // one = shows: each with its cause, as the app reports them.
            let reported = match key.key {
                Some((_, KeyKind::Equals)) => Some(Cause::Equals),
                Some((_, KeyKind::Operator)) => Some(Cause::Operator),
                _ => None,
            };
            let mut plays = app.decide(&event).0;
            on(app.theme, Some(bank.out))?;
            if let Some(cause) = reported {
                plays.extend(app.decide(&result(cause)).0);
                on(app.theme, Some(bank.out))?;
            }
            bank.take(app.theme, plays, ready, &format!("typing, press {}", i + 1))
        })
        .collect()
}

fn run(theme_path: &Path, out: &Path) -> Result<String, String> {
    let dir: PathBuf = if theme_path.is_dir() {
        theme_path.to_path_buf()
    } else if theme_path.file_name().is_some_and(|n| n == "theme.luau") {
        theme_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf()
    } else {
        return Err(format!(
            "{}: give a theme's folder, or its theme.luau",
            theme_path.display()
        ));
    };
    // An earlier render's indexes go before the theme is loaded: they are
    // written again only once this render has finished, so a render that
    // stops, however early, leaves none, and its files aren't read by
    // another's list.
    for name in ["index.txt", "index.tsv"] {
        let path = out.join(name);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    let theme = Theme::load_ready(Source::folder("dev", &dir))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    // (A module past the memory cap as it starts stops it as it loads.)
    on(&theme, None)?;
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let write = |name: &str, samples: &[i16]| {
        let path = out.join(name);
        wav::write(&path, samples).map_err(|e| format!("{}: {e}", path.display()))
    };

    let declared = theme.sounds();
    // What comes after the theme's sounds, which are listed once its hooks
    // have made the ones they make as they run.
    let mut index = String::new();
    let mut tsv = String::new();
    let mut bank = Bank {
        out,
        sounds: Vec::new(),
        lines: String::new(),
        rows: String::new(),
        bytes: 0,
        took: std::time::Duration::ZERO,
        notes: Vec::new(),
    };
    bank.make(&theme, None)?;
    // As the app shows a theme (`Hub::show_afresh`): the sounds it made as it
    // was loaded are banked, then its `style` runs for the `ctx` it starts
    // with, before any event.
    let mut styler = Styler {
        last: None,
        notes: Vec::new(),
    };
    let mut app = StandIn::new(&theme);
    styler.run(&theme, app.ctx(), &mut bank, "as the theme was loaded")?;

    let _ = writeln!(
        index,
        "\nEvents ({TAKES} in a row, on the keys or buttons that make each, where the app has them):"
    );
    let equals = stand_in::standard_key("=").ok_or("the Standard keypad has no =")?;
    for name in EVENTS {
        let mut takes = Vec::new();
        let mut deciders = Vec::new();
        let missed = bank.notes.len();
        let controls = stand_in::controls_named(name);
        for take in 0..TAKES {
            let event = match name {
                EventName::Result => stand_in::outcome(EventKind::Result, Page::Calculator),
                EventName::Error => stand_in::outcome(EventKind::Error, Page::Calculator),
                EventName::Mode => stand_in::mode(Page::Calculator),
                _ if controls.is_empty() => continue,
                _ => controls[take % controls.len()].press(),
            };
            let ready = bank.sounds.len();
            if matches!(name, EventName::Result | EventName::Error) {
                // The function hears of the key before it hears of what
                // the key came to.
                let equals = equals.press();
                // Its failing there is noted, as the app notes it.
                let asked = app.ask(&equals);
                on(&theme, Some(out))?;
                if let Some(Err(e)) = asked {
                    app.notes.push(format!("sound(): {e}"));
                }
            }
            let (plays, by) = app.decide(&event);
            on(&theme, Some(out))?;
            if !deciders.contains(&by) {
                deciders.push(by);
            }
            let what = format!("{}, take {}", name.name(), take + 1);
            takes.push(bank.take(&theme, plays, ready, &what)?);
        }
        let by: Vec<String> = deciders
            .iter()
            .map(|by| match by {
                By::Function => "sound()".to_string(),
                By::Table(found) => format!("sounds.{}", found.name()),
                By::Nobody => "nobody".to_string(),
            })
            .collect();
        let by = by.join(", ");
        if takes.iter().all(Vec::is_empty) {
            let why = match (deciders.as_slice(), declared.table.get(name)) {
                _ if bank.notes.len() > missed => {
                    "plays nothing in time (what it chose, it made then: see the notes)"
                }
                ([By::Function], _) => "plays nothing (the sound function says so)",
                (_, Some(Slot::Silent)) => "plays nothing (false)",
                _ => "plays nothing",
            };
            let _ = writeln!(index, "  {:10} {why}", name.name());
            continue;
        }
        let file = format!("event-{}.wav", name.name());
        let how = match deciders.as_slice() {
            [By::Table(found)] => {
                let entry = declared.table.find(name).map(|(_, e)| e.clone());
                let mut how = String::new();
                if *found != name {
                    let _ = write!(how, "as {}: ", found.name());
                }
                if let Some(entry) = entry {
                    let ids: Vec<String> = entry.sounds.iter().map(|s| s.0.to_string()).collect();
                    let pick = match entry.pick {
                        Pick::Cycle => "cycle",
                        Pick::Random => "random",
                        Pick::Key => "key",
                    };
                    let pan = match entry.pan {
                        Pan::At(v) => varied(v),
                        Pan::Position => "position".into(),
                    };
                    let _ = write!(
                        how,
                        "sound {} (pick {pick}), volume {}, rate {}, pan {pan}, delay {} s",
                        ids.join(", "),
                        varied(entry.volume),
                        varied(entry.rate),
                        entry.delay
                    );
                }
                how
            }
            _ => {
                // What the function chose differs from take to take: the
                // first is written out, and the second if it is of
                // another shape.
                let mut how = format!("by {by}: {}", plays_text(&takes[0]));
                if let Some(other) = takes.iter().find(|t| t.len() != takes[0].len()) {
                    let _ = write!(how, "; then {}", plays_text(other));
                }
                how
            }
        };
        let takes = in_a_row(takes, &bank.sounds);
        write(&file, &perform(&takes, &bank.sounds))?;
        row(&mut tsv, &file, "event", name.name(), &by, &takes);
        let _ = writeln!(index, "  {:10} {file}: {how}", name.name());
    }

    if declared.hook {
        let _ = writeln!(index, "\nOptions the sound function plays something for:");
        let mut any = false;
        let files = option_files(&theme.def.options);
        for (option, files) in theme.def.options.iter().zip(files) {
            // Each option is changed in a profile that has every other
            // one at its default, as a user changing that one option in a
            // fresh profile hears it: a stand-in of its own.
            let mut asker = StandIn::new(&theme);
            let again = format!("at the defaults again, before {}", option.id);
            styler.run(&theme, asker.ctx(), &mut bank, &again)?;
            for (value, file) in preview_values(option).into_iter().zip(files) {
                let text = value_text(&value);
                let name = format!("{}={text}", option.id);
                let ready = bank.sounds.len();
                // The app's `ctx` has the new value, and its `style` has
                // run for it, by the time the theme is told of the change
                // (`Hub::set_options`).
                asker.set_option(&option.id, value.clone());
                styler.run(&theme, asker.ctx(), &mut bank, &format!("for {name}"))?;
                let (plays, _) = asker.decide(&stand_in::option(&option.id, value));
                on(&theme, Some(out))?;
                let plays = bank.take(&theme, plays, ready, &name)?;
                if plays.is_empty() {
                    continue;
                }
                any = true;
                let how = plays_text(&plays);
                let takes = in_a_row(vec![plays], &bank.sounds);
                write(&file, &perform(&takes, &bank.sounds))?;
                row(&mut tsv, &file, "option", &name, "sound()", &takes);
                let _ = writeln!(index, "  {name:18} {file}: {how}");
            }
            app.notes.append(&mut asker.notes);
        }
        if !any {
            let _ = writeln!(index, "  (none)");
        }
    }

    // As somebody types: a fresh stand-in, the options at their defaults.
    let mut typist = StandIn::new(&theme);
    styler.run(
        &theme,
        typist.ctx(),
        &mut bank,
        "at the defaults again, before typing",
    )?;
    let step = RATE / TYPING_RATE;
    let takes: Vec<(usize, Vec<Play>)> = typing(&mut typist, &mut bank)?
        .into_iter()
        .enumerate()
        .map(|(i, plays)| (blocks(i as f64 * step), plays))
        .collect();
    if takes.iter().any(|(_, plays)| !plays.is_empty()) {
        write("typing.wav", &perform(&takes, &bank.sounds))?;
        let name = format!("{TYPING_PRESSES} presses at {TYPING_RATE} a second");
        row(&mut tsv, "typing.wav", "typing", &name, "", &takes[..1]);
        let _ = writeln!(index, "\nTyping:\n  typing.wav: {name}");
    }

    let mut notes: Vec<String> = theme.notes.list.iter().map(|n| n.to_string()).collect();
    notes.extend(theme.take_sound_notes().iter().map(|n| n.to_string()));
    notes.extend(theme.take_log());
    notes.append(&mut styler.notes);
    notes.extend(std::mem::take(&mut app.notes));
    notes.extend(std::mem::take(&mut typist.notes));
    notes.append(&mut bank.notes);
    notes.dedup();
    if !notes.is_empty() {
        let _ = writeln!(index, "\nNotes:");
        for note in notes {
            let _ = writeln!(index, "  {note}");
        }
    }

    // The theme's sounds first: those it made as it was loaded, then those
    // its hooks made, each after the hook that made them.
    let mut head = String::new();
    let _ = writeln!(head, "{} ({})", theme.def.meta.name, dir.display());
    let _ = writeln!(head, "\nSounds, in the order the theme makes them:");
    head.push_str(&bank.lines);
    if bank.sounds.is_empty() {
        let _ = writeln!(head, "  (none)");
    }
    let _ = writeln!(
        head,
        "  {} sounds, {:.1} KiB; made in {:.1} ms",
        bank.sounds.len(),
        bank.bytes as f64 / 1024.0,
        bank.took.as_secs_f64() * 1000.0
    );
    let index = head + &index;
    let tsv = String::from("file\tkind\tname\tby\ttakes\n") + &bank.rows + &tsv;
    write_whole(out, "index.txt", &index)?;
    write_whole(out, "index.tsv", &tsv)?;
    Ok(index)
}

/// Writes `text` to `name` in `out` whole or not at all: into a file beside
/// it, then renamed over it. A write that fails part of the way (a full
/// disk) leaves no index, which sound_check.py would read as a finished
/// render with fewer rows.
fn write_whole(out: &Path, name: &str, text: &str) -> Result<(), String> {
    let path = out.join(name);
    let part = out.join(format!("{name}.part"));
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, &path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("{}: {e}", path.display())
        })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [theme, out] = args.as_slice() else {
        eprintln!("usage: render <theme folder | theme.luau> <out folder>");
        return ExitCode::from(2);
    };
    match run(Path::new(theme), Path::new(out)) {
        Ok(index) => {
            print!("{index}");
            println!("\nWritten to {out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("render: {e}");
            ExitCode::FAILURE
        }
    }
}
