//! The WebAssembly-only experiment, M2 (docs/experiment-wasm-only.md):
//! Aurora's `style` from its own module (the built-in Aurora, built
//! from modules/aurora) returns what Luau Aurora's `style(ctx)` returns,
//! value for value (each number bit for bit, each whole one an integer
//! where Luau's is), for every palette, light and dark, at every step of
//! the opacity slider, with motion on and off, with the fonts a desktop
//! can have, and with options no Settings would save. So the app's style
//! (`Theme::style`: the `Resolved`, and the CSS written from it) is Luau
//! Aurora's.
//!
//! Its palettes are remembered as Luau Aurora remembers them (32, keyed
//! by what they are made of, a desktop's accent by its hex), so two
//! accents with one hex give the first one's palette in both.
//!
//! And the module's port of Luau's `table.sort` (modules/aurora/src/
//! sort.rs; the frost keeps the two ends of a sorted list, and which of
//! two equal entries is kept is the sort's) orders lists with ties as
//! Luau's own does.
use std::collections::BTreeMap;
use std::time::Duration;

use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue, css};

#[path = "../../../modules/aurora/src/sort.rs"]
mod sort;

mod common;

use common::differ;

fn limits() -> Limits {
    // (Dev builds of Luau are slow: the load and the style have room.)
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        ..common::limits()
    }
}

fn both() -> (Theme, Theme) {
    let luau = Theme::load_ready(common::aurora_luau(), limits()).unwrap();
    let wasm = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    assert!(!luau.is_wasm_only() && wasm.is_wasm_only());
    (luau, wasm)
}

fn text(s: &str) -> OptionValue {
    OptionValue::Text(s.into())
}

/// Options as Settings tells them (`complete_options` of what was saved).
fn told(t: &Theme, saved: &[(&str, OptionValue)]) -> BTreeMap<String, OptionValue> {
    let saved = saved
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    theme::complete_options(&t.def.options, &saved)
}

/// A palette as `ctx` tells it: what it is called here, the options and the
/// desktop's accent.
type Palette = (String, BTreeMap<String, OptionValue>, Option<[f32; 3]>);

/// The palettes as the app can tell them, and options nothing would save
/// (written into `ctx` as they are: a theme is told what it is told).
fn palettes(t: &Theme) -> Vec<Palette> {
    let mut out = Vec::new();
    for p in ["aurora", "ember", "abyss", "orchard", "graphite"] {
        out.push((p.to_string(), told(t, &[("palette", text(p))]), None));
    }
    let system = told(t, &[("palette", text("system"))]);
    out.push(("system, no accent".into(), system.clone(), None));
    // A desktop's accents: GNOME's blue, a neon yellow, grey, and two that
    // have one hex (`#333333`) but are different numbers.
    for accent in [
        [53.0 / 255.0, 132.0 / 255.0, 228.0 / 255.0],
        [0.93, 1.0, 0.05],
        [0.5, 0.5, 0.5],
        [0.2, 0.2, 0.2],
        [0.2001, 0.2, 0.2],
    ] {
        out.push((format!("system {accent:?}"), system.clone(), Some(accent)));
    }
    out.push((
        "custom, default".into(),
        told(t, &[("palette", text("custom"))]),
        None,
    ));
    out.push((
        "custom, saved".into(),
        told(
            t,
            &[
                ("palette", text("custom")),
                ("primary", text("#00FF88")),
                ("secondary", text("#123456")),
            ],
        ),
        None,
    ));
    out.push((
        "custom, grey and white".into(),
        told(
            t,
            &[
                ("palette", text("custom")),
                ("primary", text("#808080")),
                ("secondary", text("#ffffff")),
            ],
        ),
        None,
    ));
    // Told as they are: a colour with its alpha, nonsense, the wrong
    // types, text too long to be a colour, none at all.
    let raw = |p: Option<OptionValue>, q: Option<OptionValue>| {
        let mut o = told(t, &[("palette", text("custom"))]);
        o.remove("primary");
        o.remove("secondary");
        if let Some(p) = p {
            o.insert("primary".into(), p);
        }
        if let Some(q) = q {
            o.insert("secondary".into(), q);
        }
        o
    };
    out.push((
        "custom, #rrggbbaa".into(),
        raw(Some(text("#ff880080")), Some(text("#2040ff"))),
        None,
    ));
    out.push((
        "custom, nonsense".into(),
        raw(Some(text("#zzzzzz")), Some(text("ff6fb5"))),
        None,
    ));
    out.push((
        "custom, wrong types".into(),
        raw(
            Some(OptionValue::Number(3.0)),
            Some(OptionValue::Bool(true)),
        ),
        None,
    ));
    out.push((
        "custom, long".into(),
        raw(Some(text(&"#123456".repeat(40))), Some(text("#1234567"))),
        None,
    ));
    out.push(("custom, none".into(), raw(None, None), None));
    // A palette that is gone, none, or not text.
    let mut gone = told(t, &[]);
    gone.insert("palette".into(), text("gone"));
    out.push(("gone".into(), gone.clone(), None));
    gone.remove("palette");
    out.push(("no palette".into(), gone.clone(), None));
    gone.insert("palette".into(), OptionValue::Number(2.0));
    out.push(("palette 2".into(), gone, None));
    out
}

/// Both themes' style for `c`, value for value; then `Theme::style`'s
/// `Resolved` and its CSS.
fn compare(luau: &mut Theme, wasm: &mut Theme, c: &Ctx, what: &str) {
    let theirs = luau
        .style_value(c)
        .unwrap_or_else(|e| panic!("{what}: Luau: {e}"));
    let ours = wasm
        .style_value(c)
        .unwrap_or_else(|e| panic!("{what}: wasm: {e}"));
    if let Some(d) = differ(&ours, &theirs, "style") {
        panic!("{what}: {d}");
    }
    let theirs = luau.style(c).unwrap().clone();
    let ours = wasm.style(c).unwrap().clone();
    assert!(ours == theirs, "{what}: resolved");
    assert_eq!(
        css::properties(&ours.style),
        css::properties(&theirs.style),
        "{what}: CSS"
    );
}

#[test]
fn its_style_is_luau_auroras_for_every_palette_and_opacity() {
    let (mut luau, mut wasm) = both();
    let mut calls = 0;
    for (name, options, accent) in palettes(&wasm) {
        for dark in [false, true] {
            // Every step of the slider (and below it: 0.1 is the least).
            for step in 0..=100 {
                let opacity = step as f32 / 100.0;
                if step < 10 && step % 5 != 0 {
                    continue;
                }
                for motion in [true, false] {
                    if !motion && step % 10 != 0 {
                        continue;
                    }
                    let c = Ctx {
                        dark,
                        accent,
                        opacity,
                        options: options.clone(),
                        motion,
                        ..Ctx::default()
                    };
                    compare(
                        &mut luau,
                        &mut wasm,
                        &c,
                        &format!("{name} dark {dark} opacity {opacity} motion {motion}"),
                    );
                    calls += 1;
                }
            }
        }
    }
    assert!(calls > 4000, "{calls}");
    // (Not one style for everything: palettes, the dark and the slider
    // each change it.)
    let style = |palette: &str, dark: bool, opacity: f32| {
        let c = Ctx {
            dark,
            opacity,
            options: told(&wasm, &[("palette", text(palette))]),
            ..Ctx::default()
        };
        wasm.style_value(&c).unwrap()
    };
    let first = style("aurora", true, 1.0);
    for other in [
        style("ember", true, 1.0),
        style("aurora", false, 1.0),
        style("aurora", true, 0.5),
    ] {
        assert!(differ(&first, &other, "").is_some());
    }
    let struck = |t: &Theme| t.def.style.as_ref().unwrap().strikes();
    assert_eq!((struck(&luau), struck(&wasm)), (0, 0));
}

#[test]
fn its_style_takes_the_desktops_font_as_luau_auroras_does() {
    let (mut luau, mut wasm) = both();
    let options = told(&wasm, &[("palette", text("ember"))]);
    for (family, size) in [
        ("Cantarell", 14.5f32),
        ("Noto Sans CJK JP", 13.333),
        (
            "Ñandú Grötesk — ein sehr langer Name, 字体 ✓ "
                .repeat(30)
                .as_str(),
            17.25,
        ),
        ("", 0.0),
    ] {
        for dark in [false, true] {
            let c = Ctx {
                dark,
                opacity: 0.85,
                options: options.clone(),
                font: (family.to_string(), size),
                ..Ctx::default()
            };
            compare(&mut luau, &mut wasm, &c, &format!("{family:?} {size}"));
        }
    }
    // A family longer than a value's strings may be in all (1 MiB): Luau's
    // isn't taken, one failure of its hook. The module (its bytes are
    // 0.3's) reads 4,096 bytes of a family at most and answers 4,097 `?`
    // past them, which 0.3 refused as a string past 4 KiB; since round 23
    // (no cap on one string) its style is taken, of a family no font has.
    // The two differ only for a desktop font named past 4,096 bytes.
    let c = Ctx {
        options,
        font: ("x".repeat((1 << 20) + 1), 15.0),
        ..Ctx::default()
    };
    assert!(luau.style_value(&c).is_err() && wasm.style_value(&c).is_ok());
    let struck = |t: &Theme| t.def.style.as_ref().unwrap().strikes();
    assert_eq!(struck(&wasm), 0);
}

/// Two accents with one hex, after another palette and after 32 others:
/// what Luau Aurora remembers, the module remembers.
#[test]
fn it_remembers_palettes_as_luau_aurora_does() {
    let (mut luau, mut wasm) = both();
    let system = told(&wasm, &[("palette", text("system"))]);
    let at = |accent: [f32; 3], dark: bool| Ctx {
        dark,
        accent: Some(accent),
        opacity: 0.5,
        options: system.clone(),
        ..Ctx::default()
    };
    // (`#336699` both.)
    let (a, b) = ([0.2, 0.4, 0.6], [0.2019, 0.4019, 0.6019]);
    let mut seen = Vec::new();
    for (i, c) in [
        at(a, true),
        at(b, true),
        at(b, false),
        at(a, false),
        at(b, true),
    ]
    .iter()
    .enumerate()
    {
        compare(&mut luau, &mut wasm, c, &format!("accent {i}"));
        seen.push(wasm.style_value(c).unwrap());
    }
    // (The second is the first's palette: Luau's, kept by its hex.)
    assert!(differ(&seen[0], &seen[1], "").is_none());
    // Thirty-two other palettes forget them; then the second is its own.
    for i in 0..32u8 {
        let accent = [f32::from(i) / 64.0, 0.7, 0.3];
        compare(
            &mut luau,
            &mut wasm,
            &at(accent, true),
            &format!("other {i}"),
        );
    }
    compare(&mut luau, &mut wasm, &at(b, true), "the second, again");
    let second = wasm.style_value(&at(b, true)).unwrap();
    compare(&mut luau, &mut wasm, &at(a, true), "the first, again");
    // (So what was remembered mattered: built afresh, the second's palette
    // isn't the first's.)
    assert!(differ(&seen[0], &second, "").is_some());
    assert!(differ(&second, &wasm.style_value(&at(a, true)).unwrap(), "").is_none());
}

/// Luau's `table.sort` with a comparator, on `keys` (each an entry's key;
/// the entries are told apart by their place): the order it leaves them
/// in.
fn luau_sorted(lua: &gmnb_theme::mlua::Lua, keys: &[f64]) -> Vec<usize> {
    let list = lua.create_table().unwrap();
    for (i, k) in keys.iter().enumerate() {
        let e = lua.create_table().unwrap();
        e.raw_set("light", *k).unwrap();
        e.raw_set("i", i).unwrap();
        list.raw_seti(i + 1, e).unwrap();
    }
    let sort: gmnb_theme::mlua::Function = lua
        .load("return function(t) table.sort(t, function(a, b) return a.light < b.light end) end")
        .eval()
        .unwrap();
    sort.call::<()>(list.clone()).unwrap();
    (1..=keys.len())
        .map(|i| {
            let e: gmnb_theme::mlua::Table = list.raw_get(i).unwrap();
            e.raw_get::<usize>("i").unwrap()
        })
        .collect()
}

#[test]
fn the_modules_sort_is_luaus() {
    let lua = gmnb_theme::mlua::Lua::new();
    let mut x: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let mut lists: Vec<Vec<f64>> = Vec::new();
    for _ in 0..3000 {
        let len = next(90) as usize;
        let range = 1 + next(6);
        lists.push((0..len).map(|_| next(range) as f64).collect());
    }
    // Sorted, reversed, all equal, organ pipes, sawteeth: what drives a
    // quicksort deep enough for its heap sort.
    for len in [2usize, 3, 4, 5, 31, 32, 33, 64, 200, 1000] {
        let n = len as f64;
        lists.push((0..len).map(|i| i as f64).collect());
        lists.push((0..len).map(|i| n - i as f64).collect());
        lists.push(vec![1.0; len]);
        lists.push((0..len).map(|i| (i.min(len - i)) as f64).collect());
        lists.push((0..len).map(|i| (i % 7) as f64).collect());
        lists.push((0..len).map(|i| ((i * i) % 11) as f64).collect());
    }
    for keys in &lists {
        let mut ours: Vec<(f64, usize)> = keys.iter().copied().zip(0..).collect();
        sort::sort(&mut ours, &mut |a, b| a.0 < b.0);
        let ours: Vec<usize> = ours.iter().map(|e| e.1).collect();
        assert_eq!(ours, luau_sorted(&lua, keys), "{keys:?}");
    }
}
