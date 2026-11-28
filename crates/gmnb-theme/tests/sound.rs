//! Sound in a theme: the chapter's recipes and `sounds` table, and the
//! example theme's sounds, written in Luau, come out as the chapter
//! promises; and the name each event is given.

#[path = "../../gmnb-sound/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use gmnb_sound::{
    Entry, EventName, Pan, Pick, Recipe, Slot, SoundId, SoundSource, Varied, prepare_all, render,
};
use gmnb_theme::Limits;
use gmnb_theme::theme::{Source, Theme};

/// A theme folder of this test's own, with `source` as its theme.luau.
struct Folder(PathBuf);

impl Folder {
    fn new(source: &str) -> Folder {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-theme-sound-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("sounds")).unwrap();
        std::fs::write(dir.join("theme.luau"), source).unwrap();
        Folder(dir)
    }

    fn load(&self) -> Theme {
        Theme::load(Source::folder("test", &self.0), Limits::default())
            .unwrap_or_else(|e| panic!("the theme didn't load: {e}"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Loads a theme whose file is `body` followed by a plain theme table.
fn theme(body: &str) -> (Theme, Folder) {
    let folder = Folder::new(&format!("{body}\nreturn {{ api = 1, name = \"T\" }}"));
    (folder.load(), folder)
}

fn recipes(theme: &Theme) -> Vec<Recipe> {
    theme
        .sounds()
        .sounds
        .into_iter()
        .map(|s| match s {
            SoundSource::Synth(r) => r,
            other => panic!("not a recipe: {other:?}"),
        })
        .collect()
}

fn notes(theme: &Theme) -> Vec<String> {
    theme
        .take_sound_notes()
        .iter()
        .map(|n| n.to_string())
        .collect()
}

// ---- The chapter's recipes, as it writes them -----------------------------------

/// docs/theming-media.md, "Test vectors", the Luau as printed there (it
/// was transcribed by hand from the reference's Rust and not run).
const CHAPTER: &str = r#"
local click = { gain = 0.5, layers = {
	{ freq = { 950, 420, time = 0.03 }, env = { attack = 0.0005, decay = 0.045 } },
	{ freq = { 2400, 1800, time = 0.012 }, env = { attack = 0, decay = 0.015 }, gain = 0.15 },
	{ wave = "noise", seed = 1, filter = { type = "bandpass", freq = 3800, q = 1.2 },
	  env = { attack = 0, decay = 0.012 }, gain = 0.35 },
} }

local function bell(note, at, pan, gain)
	return { freq = note, fm = { ratio = 3.5, index = { 2.6, 0.05, time = 0.35 } },
	         env = { attack = 0.002, decay = 0.9 }, at = at, pan = pan, gain = gain }
end
local chime = { gain = 0.4, length = 1.6,
	layers = { bell("E6", 0, -0.3, 1), bell("G#6", 0.075, 0.3, 0.85),
	           { freq = "E7", detune = 7, env = { attack = 0.004, decay = 0.6 }, gain = 0.2 } },
	effects = { { type = "reverb", size = 0.55, damp = 0.3, mix = 0.3 } } }

local function growl(freq, at)
	local env = { attack = 0.004, decay = 0.02, sustain = 0.8, hold = 0.07, release = 0.04 }
	local fall = { freq, freq * 0.94, time = 0.12, curve = "linear" }
	return { wave = "square", width = 0.35, freq = fall, env = env, at = at,
	         filter = { type = "lowpass", freq = 900, q = 0.8 } },
	       { wave = "saw", freq = fall, detune = 14, env = env, at = at, gain = 0.5,
	         filter = { type = "lowpass", freq = 700, q = 0.7 } }
end
local a1, a2 = growl(116.5, 0)
local b1, b2 = growl(98, 0.15)
local buzz = { gain = 0.42, layers = { a1, a2, b1, b2 },
	effects = { { type = "drive", amount = 0.25 } } }
"#;

#[test]
fn the_chapters_luau_recipes_give_the_chapters_hashes() {
    let (theme, _folder) = theme(&format!(
        "{CHAPTER}\nlocal s = {{ gmnb.synth(click), gmnb.synth(chime), gmnb.synth(buzz) }}"
    ));
    assert_eq!(notes(&theme), Vec::<String>::new());
    let made = recipes(&theme);
    assert_eq!(made.len(), 3);
    // The recipes read from Luau are the reference's own values...
    assert_eq!(made[0], common::click_soft());
    assert_eq!(made[1], common::chime_glass());
    assert_eq!(made[2], common::error_buzz());
    // ...and render to the chapter's test vectors.
    for (recipe, frames, sha) in [
        (
            &made[0],
            2184,
            "21c869ae7b1c53cb7049330a055fc4e7be80f991af3e04719b7ceaa69b5ce816",
        ),
        (
            &made[1],
            65_624,
            "767b821cea4900be32d7dac2bc441c0f6d000eabe1753ed477e1064f6a118dd1",
        ),
        (
            &made[2],
            13_632,
            "02c74414c9ac4e7a4180a032de47c27634d14f41983af170d484e2d9bbcd1579",
        ),
    ] {
        let samples = render(recipe);
        assert_eq!(samples.len(), frames * 2);
        assert_eq!(common::hash(&samples), sha);
    }
}

/// The ten example sounds as the example theme writes them
/// (crates/gmnb-sound/examples/example-sounds/theme.luau).
#[test]
fn the_example_themes_sounds_are_the_designs_ten() {
    let folder = Folder::new(include_str!(
        "../../gmnb-sound/examples/example-sounds/theme.luau"
    ));
    let theme = folder.load();
    assert_eq!(notes(&theme), Vec::<String>::new());
    assert!(theme.notes.is_empty(), "{:?}", theme.notes);
    let made = recipes(&theme);
    let expected = common::sounds();
    assert_eq!(made.len(), expected.len());
    for (got, (name, want)) in made.iter().zip(&expected) {
        assert_eq!(got, want, "{name}");
    }
    let hashes: Vec<String> = prepare_all(&theme.sounds().sounds)
        .iter()
        .map(|s| common::hash(s.as_ref().unwrap()))
        .collect();
    assert_eq!(
        hashes,
        [
            "21c869ae7b1c53cb7049330a055fc4e7be80f991af3e04719b7ceaa69b5ce816",
            "028a27b50a1d472fbf2256664b35312c3dd892ea5c6feab1647ced516fe21d6d",
            "767b821cea4900be32d7dac2bc441c0f6d000eabe1753ed477e1064f6a118dd1",
            "02c74414c9ac4e7a4180a032de47c27634d14f41983af170d484e2d9bbcd1579",
            "5cfc54bfc7502b15cad28a86a657821eb084c3942f95112c601e253745ce65b8",
            "d3574b812dabd00fb4a1d7499c3b210f444806dd018c347e612c77b5d400aa72",
            "89d243d184fa4500c362abe06bf109f24407aaa1f61e254f17d9003126494821",
            "945360c5e814fbb417c06289e9872e5b46265e775ae8737c45e053f9c601c8c8",
            "2da49fbc9e754d97ed782346f8f94169348ebe587defeee4d926ef7dce804038",
            "f3c7d902b905bd29936bf9e96f4299678d9db7bf2449372a2f12849606317e3e",
        ]
    );
    // Its table: every kind of entry.
    let sounds = theme.sounds();
    assert!(sounds.any() && !sounds.hook);
    let table = &sounds.table;
    let (found, key) = table.find(EventName::Digit).unwrap();
    assert_eq!(found, EventName::Key);
    assert_eq!(key.pick, Pick::Key);
    assert_eq!(key.pan, Pan::Position);
    assert_eq!(key.rate, Varied::Range(0.94, 1.06));
    assert_eq!(
        table.find(EventName::Equals).unwrap().1.sounds,
        [SoundId(5)]
    );
    assert_eq!(
        table.find(EventName::Toggle).unwrap().1.sounds,
        [SoundId(7), SoundId(8)]
    );
    assert_eq!(table.find(EventName::Result).unwrap().1.delay, 0.06);
    assert_eq!(table.find(EventName::Memory).unwrap().0, EventName::Button);
}

/// The chapter's opening example ("A living background and key sounds"):
/// a two-layer click and a two-bell chime. Their samples are pinned here.
#[test]
fn the_chapters_opening_example() {
    let (theme, _folder) = theme(
        r#"
local click = gmnb.synth({
	gain = 0.5,
	layers = {
		{ freq = { 950, 420, time = 0.03 }, env = { attack = 0.0005, decay = 0.045 } },
		{ wave = "noise", seed = 1, filter = { type = "bandpass", freq = 3800, q = 1.2 },
		  env = { attack = 0, decay = 0.012 }, gain = 0.35 },
	},
})
local function bell(note, at, pan)
	return { freq = note, fm = { ratio = 3.5, index = { 2.6, 0.05, time = 0.35 } },
	         env = { attack = 0.002, decay = 0.9 }, at = at, pan = pan }
end
local chime = gmnb.synth({
	gain = 0.4, length = 1.6,
	layers = { bell("E6", 0, -0.3), bell("G#6", 0.075, 0.3) },
	effects = { { type = "reverb", size = 0.55, damp = 0.3, mix = 0.3 } },
})
"#,
    );
    assert_eq!(notes(&theme), Vec::<String>::new());
    let made = prepare_all(&theme.sounds().sounds);
    let got: Vec<(usize, String)> = made
        .iter()
        .map(|s| {
            let s = s.as_ref().unwrap();
            (s.len() / 2, common::hash(s))
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                2184,
                "bcb5fc8d40bd3c4c30635406a15139085b6885373ec5b2aea28a77a2ec9e2be3".to_string()
            ),
            (
                65_914,
                "50fff1b3296d0b7de2026c01160bac13fb0717a3c4ccde259bfa84ae4cd32fc7".to_string()
            ),
        ]
    );
}

// ---- gmnb.synth: what it makes of a recipe ----------------------------------------

// ---- gmnb.sound ------------------------------------------------------------------

// ---- The `sounds` table ------------------------------------------------------------

fn table_of(body: &str) -> (gmnb_sound::SoundTable, Vec<String>) {
    let folder = Folder::new(&format!(
        "local a = gmnb.synth({{ layers = {{ {{ freq = 300 }} }} }})\n\
         local b = gmnb.synth({{ layers = {{ {{ freq = 400 }} }} }})\n\
         local c = gmnb.synth({{ layers = {{ {{ freq = 500 }} }} }})\n\
         return {{ api = 1, name = \"T\", sounds = {body} }}"
    ));
    let theme = folder.load();
    let notes = theme.notes.list.iter().map(|n| n.to_string()).collect();
    (theme.def.sounds.clone(), notes)
}

#[test]
fn the_sounds_table_as_the_chapter_writes_it() {
    let (table, notes) = table_of(
        r#"{
	press = a,
	digit = { sound = { a, b, c }, pick = "cycle" },
	operator = { sound = a, rate = 0.8 },
	equals = false,
	backspace = { sound = a, rate = 1.5, volume = 0.6 },
	result = { sound = b, delay = 0.04 },
	error = c,
	key = { sound = a, rate = { 0.96, 1.04 }, pan = "position", pick = "key" },
	mode = { sound = c, pan = { 0.5, -0.5 }, volume = { 0.2, 0.4 }, pick = "random" },
}"#,
    );
    assert_eq!(notes, Vec::<String>::new());
    let entry = |name| match table.get(name) {
        Some(Slot::Entry(e)) => e.clone(),
        other => panic!("{name:?}: {other:?}"),
    };
    assert_eq!(entry(EventName::Press), Entry::plain(SoundId(1)));
    assert_eq!(entry(EventName::Error), Entry::plain(SoundId(3)));
    let digit = entry(EventName::Digit);
    assert_eq!(digit.sounds, [SoundId(1), SoundId(2), SoundId(3)]);
    assert_eq!(digit.pick, Pick::Cycle);
    assert_eq!(entry(EventName::Operator).rate, Varied::One(0.8));
    assert_eq!(table.get(EventName::Equals), Some(&Slot::Silent));
    let back = entry(EventName::Backspace);
    assert_eq!(
        (back.rate, back.volume),
        (Varied::One(1.5), Varied::One(0.6))
    );
    assert_eq!(entry(EventName::Result).delay, 0.04);
    let key = entry(EventName::Key);
    assert_eq!(key.rate, Varied::Range(0.96, 1.04));
    assert_eq!((key.pan, key.pick), (Pan::Position, Pick::Key));
    let mode = entry(EventName::Mode);
    // A range is low to high, whichever way it was written.
    assert_eq!(mode.pan, Pan::At(Varied::Range(-0.5, 0.5)));
    assert_eq!(mode.volume, Varied::Range(0.2, 0.4));
    assert_eq!(mode.pick, Pick::Random);
    assert_eq!(table.get(EventName::Func), None);
    // Names with no entry use the next of their row; `false` stops.
    assert_eq!(table.find(EventName::Func).unwrap().0, EventName::Key);
    assert_eq!(table.find(EventName::Memory).unwrap().0, EventName::Press);
    assert_eq!(table.find(EventName::Equals), None);
}

// ---- Events ------------------------------------------------------------------------

#[test]
fn an_event_gets_its_name() {
    use gmnb_theme::events::{Action, Event, EventKind, KeyKind, Page, Source as From, Via};
    use gmnb_theme::sound::{across, answers, event_name, trigger};
    let rect = [100.0, 50.0, 40.0, 20.0];
    let at = |kind, page| Event::at(kind, page, rect);
    let key = |kind| Event {
        source: Some(From::Key),
        via: Some(Via::Pointer),
        key: Some((Some(7), kind)),
        ..at(EventKind::Press, Page::Calculator)
    };
    for (kind, name) in [
        (KeyKind::Number, EventName::Digit),
        (KeyKind::Operator, EventName::Operator),
        (KeyKind::Func, EventName::Func),
        (KeyKind::Equals, EventName::Equals),
        (KeyKind::Toggle, EventName::Toggle),
        (KeyKind::Other, EventName::Func),
    ] {
        assert_eq!(event_name(&key(kind)), Some(name));
    }
    // What a control does comes before what it is: C is a function key.
    let with = |action, kind| Event {
        action: Some(action),
        ..key(kind)
    };
    assert_eq!(
        event_name(&with(Action::Clear, KeyKind::Func)),
        Some(EventName::Clear)
    );
    assert_eq!(
        event_name(&with(Action::Backspace, KeyKind::Other)),
        Some(EventName::Backspace)
    );
    let button = Event {
        source: Some(From::Button),
        ..at(EventKind::Press, Page::Converter)
    };
    assert_eq!(event_name(&button), Some(EventName::Button));
    let memory = Event {
        action: Some(Action::Memory),
        ..button.clone()
    };
    assert_eq!(event_name(&memory), Some(EventName::Memory));
    // Results and errors are the Calculator page's. Results only those
    // that end a calculation: brought about by = or a function key, not
    // the running total an operator shows. An error whatever brought it
    // about. A mode is a mode.
    use gmnb_theme::events::Cause;
    let ended = |kind, page, cause| Event {
        cause,
        ..at(kind, page)
    };
    for (cause, name) in [
        (Some(Cause::Equals), Some(EventName::Result)),
        (Some(Cause::Function), Some(EventName::Result)),
        (Some(Cause::Operator), None),
        (Some(Cause::Digit), None),
        (Some(Cause::Memory), None),
        (Some(Cause::Clear), None),
        (None, None),
    ] {
        assert_eq!(
            event_name(&ended(EventKind::Result, Page::Calculator, cause)),
            name
        );
        assert_eq!(
            event_name(&ended(EventKind::Error, Page::Calculator, cause)),
            Some(EventName::Error)
        );
    }
    let equals = Some(Cause::Equals);
    assert_eq!(
        event_name(&ended(EventKind::Result, Page::Converter, equals)),
        None
    );
    assert_eq!(
        event_name(&ended(EventKind::Error, Page::Date, equals)),
        None
    );
    // What a press brings about.
    assert_eq!(Cause::of_press(None, Some(KeyKind::Equals)), Cause::Equals);
    assert_eq!(
        Cause::of_press(None, Some(KeyKind::Operator)),
        Cause::Operator
    );
    assert_eq!(Cause::of_press(None, Some(KeyKind::Func)), Cause::Function);
    assert_eq!(Cause::of_press(None, Some(KeyKind::Number)), Cause::Digit);
    assert_eq!(
        Cause::of_press(Some(Action::Clear), Some(KeyKind::Func)),
        Cause::Clear
    );
    assert_eq!(Cause::of_press(Some(Action::Memory), None), Cause::Memory);
    assert_eq!(Cause::of_press(None, None), Cause::Button);
    // A result that followed an assistive press is not answered either.
    let after = Event {
        via: Some(Via::Assistive),
        ..ended(EventKind::Result, Page::Calculator, equals)
    };
    assert!(!answers(&after));
    assert_eq!(
        event_name(&at(EventKind::Mode, Page::Graphing)),
        Some(EventName::Mode)
    );
    assert_eq!(event_name(&at(EventKind::Option, Page::Settings)), None);
    assert_eq!(event_name(&at(EventKind::Show, Page::Calculator)), None);

    // Sound answers these five kinds, however the control was used,
    // except through the accessibility interface.
    assert!(answers(&key(KeyKind::Number)));
    assert!(answers(&at(EventKind::Option, Page::Settings)));
    assert!(answers(&at(EventKind::Result, Page::Converter)));
    assert!(!answers(&at(EventKind::Show, Page::Calculator)));
    let keyboard = Event {
        via: Some(Via::Keyboard),
        ..key(KeyKind::Number)
    };
    assert!(answers(&keyboard));
    let assistive = Event {
        via: Some(Via::Assistive),
        ..key(KeyKind::Number)
    };
    assert!(!answers(&assistive));

    // Where it happened: the middle of its control, across a window.
    let e = key(KeyKind::Number);
    assert_eq!(e.x, 120.0);
    assert_eq!(across(&e, 240.0), 0.0);
    assert_eq!(across(&e, 480.0), -0.5);
    assert_eq!(across(&e, 60.0), 1.0);
    assert_eq!(across(&e, 0.0), 0.0);
    let t = trigger(&e, 480.0);
    assert_eq!((t.key, t.across), (Some(7), Some(0.25)));
    assert_eq!(trigger(&button, 240.0).key, None);
}
