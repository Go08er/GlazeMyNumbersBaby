//! The WebAssembly-only experiment, M2 (docs/experiment-wasm-only.md):
//! Aurora as its theme.wasm alone (the built-in Aurora since 0.4, built
//! from modules/aurora) has Luau Aurora's theme table, but for its hooks: the
//! same name and words, fonts, credits, options (their choices, defaults,
//! labels, groups, actions), layers' flags, the same sounds table and the
//! same recipes, declared in the same order. Its options' values come out
//! the same from any saved settings, and loaded under Aurora's own id it
//! takes the settings saved for Luau Aurora as they are. Its hooks so far
//! are each one Luau Aurora has, at the same place; those it has answer
//! as Luau's do; and alone it draws its background as M1's hybrid does,
//! whose frames M1 holds to Luau's (tests/aurora_wasm.rs).
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gmnb_theme::Op;
use gmnb_theme::events::{Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{Drawn, Frame, LayerKind};
use gmnb_theme::theme::{self, OptionDef, OptionKind, Source, Theme, ThemeDef};
use gmnb_theme::{Ctx, Limits, OptionValue};

fn limits() -> Limits {
    // (Dev builds of Luau are slow: the load has room.)
    Limits {
        load: std::time::Duration::from_secs(20),
        ..Limits::default()
    }
}

/// Luau Aurora (tests/themes/aurora-luau: the built-in until 0.4, the
/// reference now), under Aurora's id.
fn luau_aurora() -> Source {
    Source::folder(
        "aurora",
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/themes/aurora-luau"),
    )
}

fn both() -> (Theme, Theme) {
    let luau = Theme::load_ready(luau_aurora(), limits()).unwrap();
    let wasm = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    assert!(!luau.is_wasm_only() && wasm.is_wasm_only());
    (luau, wasm)
}

/// An option, its hooks left out.
fn plain(o: &OptionDef) -> String {
    let kind = match &o.kind {
        OptionKind::Choice { choices, .. } => format!("choice {choices:?}"),
        other => format!("{other:?}"),
    };
    let actions: Vec<_> = o.actions.iter().map(|a| (&a.label, &a.tooltip)).collect();
    format!(
        "{} {kind} {:?} {:?} {:?} {:?} {actions:?}",
        o.id, o.label, o.description, o.group, o.default
    )
}

/// A theme table, its hooks left out.
fn plain_def(d: &ThemeDef) -> String {
    let layers: Vec<_> = d
        .layers
        .iter()
        .map(|(name, l)| (name, &l.events, l.pointer, l.unfaded))
        .collect();
    let options: Vec<String> = d.options.iter().map(plain).collect();
    format!(
        "{:?}\n{:?}\n{:?}\n{options:#?}\n{layers:?}\n{:?}",
        d.meta, d.fonts, d.credits, d.sounds
    )
}

/// Each hook: where it is in the table.
fn hooks(d: &ThemeDef) -> Vec<String> {
    let mut out = Vec::new();
    if d.style.is_some() {
        out.push("style".to_string());
    }
    if d.sound.is_some() {
        out.push("sound".to_string());
    }
    for (name, l) in &d.layers {
        if l.draw.is_some() {
            out.push(format!("layers.{name}.draw"));
        }
        if l.place.is_some() {
            out.push(format!("layers.{name}.place"));
        }
    }
    for o in &d.options {
        if let OptionKind::Choice {
            preview: Some(_), ..
        } = &o.kind
        {
            out.push(format!("{}.preview", o.id));
        }
        if o.visible.is_some() {
            out.push(format!("{}.visible", o.id));
        }
        for (i, _) in o.actions.iter().enumerate() {
            out.push(format!("{}.actions[{}].run", o.id, i + 1));
        }
    }
    out
}

#[test]
fn its_table_is_luau_auroras_but_for_its_hooks() {
    let (luau, wasm) = both();
    assert!(wasm.notes.is_empty(), "{:?}", wasm.notes);
    assert!(luau.notes.is_empty(), "{:?}", luau.notes);
    assert_eq!(plain_def(&wasm.def), plain_def(&luau.def));
    // Its hooks so far are Luau Aurora's, each where Luau's is.
    let (theirs, ours) = (hooks(&luau.def), hooks(&wasm.def));
    assert!(
        ours.iter().all(|h| theirs.contains(h)),
        "{ours:?} within {theirs:?}"
    );
    for wanted in [
        "layers.background.draw",
        "system_note.visible",
        "primary.visible",
        "secondary.visible",
        "secondary.actions[1].run",
    ] {
        assert!(ours.iter().any(|h| h == wanted), "{wanted}: {ours:?}");
    }
    // Its fonts and credits, the same files.
    assert_eq!(wasm.credits(), luau.credits());
    assert_eq!(wasm.font_files().len(), luau.font_files().len());
}

#[test]
fn its_sounds_are_luau_auroras_declared_in_the_same_order() {
    let (luau, wasm) = both();
    let (ours, theirs) = (wasm.sounds(), luau.sounds());
    assert_eq!(theirs.sounds.len(), 13);
    // Every recipe, field by field, and each sound's id.
    assert_eq!(ours.sounds, theirs.sounds);
    assert_eq!(ours.table, theirs.table);
    assert_eq!(wasm.sounds_declared(), luau.sounds_declared());
    // (`hook`: whether the theme has a `sound` function, a hook; the
    // module's is to come with its port.)
    assert_eq!(ours.hook, wasm.def.sound.is_some());
    assert_eq!(wasm.take_sound_notes(), luau.take_sound_notes());
}

/// Saved settings as a user's could be: none, each palette, colours,
/// values that don't fit (a gone choice, a colour that isn't one, the
/// wrong types), and keys no option has.
fn saved_maps() -> Vec<BTreeMap<String, OptionValue>> {
    let text = |s: &str| OptionValue::Text(s.into());
    let mut out = vec![BTreeMap::new()];
    for (palette, _) in [
        ("aurora", 0),
        ("ember", 0),
        ("abyss", 0),
        ("orchard", 0),
        ("graphite", 0),
        ("system", 0),
        ("custom", 0),
    ] {
        out.push(BTreeMap::from([("palette".to_string(), text(palette))]));
    }
    out.push(BTreeMap::from([
        ("palette".to_string(), text("custom")),
        ("primary".to_string(), text("#00FF88")),
        ("secondary".to_string(), text("#123456")),
        ("living".to_string(), OptionValue::Bool(false)),
    ]));
    out.push(BTreeMap::from([
        ("palette".to_string(), text("gone")),
        ("primary".to_string(), text("#zzzzzz")),
        ("secondary".to_string(), OptionValue::Number(3.0)),
        ("living".to_string(), text("yes")),
        ("system_note".to_string(), OptionValue::Bool(true)),
        ("unknown".to_string(), text("x")),
    ]));
    out
}

fn ctx(options: BTreeMap<String, OptionValue>, dark: bool) -> Ctx {
    Ctx {
        dark,
        options,
        ..Ctx::default()
    }
}

#[test]
fn its_options_come_out_as_luau_auroras_and_answer_alike() {
    let (luau, wasm) = both();
    for saved in saved_maps() {
        let ours = theme::complete_options(&wasm.def.options, &saved);
        let theirs = theme::complete_options(&luau.def.options, &saved);
        assert_eq!(ours, theirs, "{saved:?}");
        // What Settings shows for them, and what Complement makes of them.
        for dark in [false, true] {
            let c = ctx(ours.clone(), dark);
            for (o, l) in wasm.def.options.iter().zip(&luau.def.options) {
                assert_eq!(
                    wasm.visible(o, &c),
                    luau.visible(l, &c),
                    "{}: {saved:?}",
                    o.id
                );
                for (a, b) in o.actions.iter().zip(&l.actions) {
                    assert_eq!(
                        wasm.run_action(a, &c).unwrap(),
                        luau.run_action(b, &c).unwrap(),
                        "{}: {saved:?}",
                        o.id
                    );
                }
            }
        }
    }
    let struck = |t: &Theme| {
        t.def
            .options
            .iter()
            .flat_map(|o| o.visible.iter().chain(o.actions.iter().map(|a| &a.run)))
            .any(|h| h.strikes() > 0)
    };
    assert!(!struck(&wasm) && !struck(&luau));
}

/// Settings are kept by theme id: the WebAssembly Aurora, the built-in
/// `aurora` since 0.4 (here its folder as GMNB writes it), is told what
/// was saved for Luau Aurora, and takes it as Luau Aurora does: a
/// profile's saved Aurora options carry over.
#[test]
fn under_auroras_id_it_takes_what_was_saved_for_luau_aurora() {
    let dir =
        std::env::temp_dir().join(format!("gmnb-aurora-wasm-as-aurora-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let carried = theme::BUILT_IN.iter().find(|b| b.id == "aurora").unwrap();
    assert!(carried.source.is_none());
    for (path, bytes) in carried.files {
        let to = dir.join(path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    let wasm = Theme::load_ready(Source::folder("aurora", &dir), limits()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let luau = Theme::load_ready(luau_aurora(), limits()).unwrap();
    assert!(
        wasm.is_wasm_only() && wasm.notes.is_empty(),
        "{:?}",
        wasm.notes
    );
    assert_eq!(wasm.source.id, luau.source.id);
    for saved in saved_maps() {
        // The settings, by theme id, as the app keeps them.
        let profile = BTreeMap::from([(luau.source.id.clone(), saved)]);
        let told = |t: &Theme| {
            let saved = profile.get(&t.source.id).cloned().unwrap_or_default();
            ctx(theme::complete_options(&t.def.options, &saved), true)
        };
        assert_eq!(told(&wasm), told(&luau));
    }
    // It draws its background from what it was told (M1's port).
    assert!(wasm.draws(LayerKind::Background));
}

// ---- Drawing alone ----------------------------------------------------------------

/// What a picture op shows (what, where, its size and pixels); None for
/// another op.
type Shown = (String, [f32; 4], u32, u32, Vec<u8>);

fn picture(theme: &Theme, op: &Op) -> Option<Shown> {
    match op {
        Op::Image {
            canvas: Some(c),
            rect,
            ..
        } => Some(("light".into(), *rect, c.width, c.height, c.pixels.to_vec())),
        Op::Tile {
            image,
            rect,
            filter,
            canvas,
        } => {
            let (w, h, px) = match canvas {
                Some(c) => (c.width, c.height, c.pixels.to_vec()),
                None => {
                    let p = theme.api().still(*image).expect("a tile's pixels");
                    (p.width, p.height, p.pixels)
                }
            };
            Some((format!("tile {filter:?}"), *rect, w, h, px))
        }
        _ => None,
    }
}

/// The same ops (pictures by what they show) and asks: the pictures'
/// pixels compared.
fn same(what: &str, o: &Theme, n: &Theme, a: &Drawn, b: &Drawn) -> usize {
    let (x, y) = (&a.list.ops, &b.list.ops);
    assert_eq!(x.len(), y.len(), "{what}: ops");
    let mut pixels = 0;
    for (i, (p, q)) in x.iter().zip(y).enumerate() {
        match (picture(o, p), picture(n, q)) {
            (None, None) => assert_eq!(p, q, "{what}: op {i}"),
            (Some(p), Some(q)) => {
                assert!(p == q, "{what}: op {i} ({})", p.0);
                pixels += p.4.len() / 4;
            }
            _ => panic!("{what}: op {i}: {p:?} against {q:?}"),
        }
    }
    assert_eq!(
        (a.again, a.retry, a.due),
        (b.again, b.retry, b.due),
        "{what}"
    );
    pixels
}

/// The module's clock: a millionth of a second a call, as M1's quiet one.
fn quiet(theme: &Theme) {
    let now = Rc::new(Cell::new(0.0f64));
    theme.set_own_clock(Some(Rc::new(move || {
        now.set(now.get() + 0.000001);
        now.get()
    })));
}

/// Luau Aurora's folder with the module beside its theme.luau: M1's
/// hybrid, its background from the module.
fn hybrid() -> Theme {
    let dir = std::env::temp_dir().join(format!("gmnb-aurora-hybrid-m2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let reference = luau_aurora();
    for path in [
        "theme.luau",
        "light.wasm",
        "grain.wasm",
        "fonts/Outfit-Variable.ttf",
        "fonts/OFL-Outfit.txt",
    ] {
        let to = dir.join(path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(reference.dir().unwrap().join(path), to).unwrap();
    }
    let carried = theme::BUILT_IN.iter().find(|b| b.id == "aurora").unwrap();
    let (_, module) = carried
        .files
        .iter()
        .find(|(name, _)| *name == "theme.wasm")
        .unwrap();
    std::fs::write(dir.join("theme.wasm"), module).unwrap();
    let t = Theme::load_ready(Source::folder("aurora", &dir), limits()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!t.is_wasm_only() && t.notes.is_empty(), "{:?}", t.notes);
    t
}

#[test]
fn alone_it_draws_its_background_as_the_hybrid_does_and_is_never_struck() {
    let text = |s: &str| OptionValue::Text(s.into());
    let mut press = Event::at(
        EventKind::Press,
        Page::Calculator,
        [300.0, 400.0, 85.0, 55.0],
    );
    press.source = Some(PressSource::Key);
    press.via = Some(Via::Pointer);
    press.key = Some((Some(4), KeyKind::Number));
    let (mut ops, mut pixels) = (0, 0);
    for (palette, dark, opacity, w, h) in [
        ("aurora", true, 1.0f32, 760.0f32, 640.0f32),
        ("ember", false, 1.0, 1280.0, 800.0),
        ("custom", true, 0.6, 900.0, 700.0),
    ] {
        let (o, n) = (
            hybrid(),
            Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap(),
        );
        quiet(&o);
        quiet(&n);
        let saved = BTreeMap::from([("palette".to_string(), text(palette))]);
        let mut c = ctx(theme::complete_options(&n.def.options, &saved), dark);
        c.opacity = opacity;
        for i in 0..40 {
            let t = f64::from(i) / 30.0;
            let events: Vec<(f64, &Event)> = if (5..30).contains(&i) {
                vec![(t - 5.0 / 30.0, &press)]
            } else {
                Vec::new()
            };
            let f = Frame {
                time: t,
                dt: 1.0 / 30.0,
                events,
                ..Frame::sized(w, h)
            };
            let draw = |theme: &Theme| {
                theme.api().set_clock(Rc::new(move || 100.0 + t));
                theme
                    .draw(LayerKind::Background, &c, &f)
                    .unwrap_or_else(|e| panic!("{e:?}"))
            };
            let (a, b) = (draw(&o), draw(&n));
            ops += b.list.ops.len();
            pixels += same(&format!("{palette} {dark} {i}"), &o, &n, &a, &b);
        }
        assert!(
            n.hooks()
                .iter()
                .all(|(_, strikes, off)| *strikes == 0 && !off),
            "{:?}",
            n.hooks()
        );
    }
    // Stars, the mask, the light, the grain: every frame drawn.
    assert!(
        ops > 120 * 100 && pixels > 120 * 192 * 192,
        "{ops} ops, {pixels} pixels"
    );
}
