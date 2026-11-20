//! Round 0, area F: the tables a hook is handed hold what `types/gmnb.d.luau`
//! says they hold, no more and no fewer (contract.rs checks the names of
//! `gmnb` and of `draw`; this is the frame, `ctx`, an event, a key, a
//! readout's value, a preview's table, and the pictures' and modules').

use std::collections::BTreeSet;
use std::time::Duration;

use gmnb_theme::events::KeyKind;
use gmnb_theme::events::{Action, Cause, Event, EventKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind, Role,
};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn declarations() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../types/gmnb.d.luau"
    ))
    .unwrap()
}

/// The fields of `export type <name> = { ... }`: all of them, and those
/// that must always be there (not optional).
fn declared(d: &str, name: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let start = d
        .find(&format!("export type {name} = {{"))
        .unwrap_or_else(|| panic!("no type {name}"));
    let body = &d[start..];
    let first = body.lines().next().unwrap();
    let mut all = BTreeSet::new();
    let mut required = BTreeSet::new();
    if let Some(inline) = first
        .split_once("= {")
        .and_then(|(_, rest)| rest.strip_suffix('}'))
    {
        // `export type X = { a: A, b: B? }` on one line.
        let mut depth = 0;
        let mut part = String::new();
        let mut parts = Vec::new();
        for c in inline.chars() {
            match c {
                '{' | '(' => depth += 1,
                '}' | ')' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(std::mem::take(&mut part));
                    continue;
                }
                _ => {}
            }
            part.push(c);
        }
        parts.push(part);
        for p in parts {
            let Some((field, ty)) = p.trim().split_once(':') else {
                continue;
            };
            all.insert(field.to_string());
            if !ty.trim().ends_with('?') {
                required.insert(field.to_string());
            }
        }
        return (all, required);
    }
    let end = body.find("\n}\n").expect("the type ends");
    for line in body[..end].lines().skip(1) {
        if !line.starts_with('\t')
            || line.starts_with("\t\t")
            || line.trim_start().starts_with("--")
        {
            continue;
        }
        let Some((field, rest)) = line.trim_start().split_once(':') else {
            continue;
        };
        let (field, field_optional) = match field.strip_suffix('?') {
            Some(f) => (f, true),
            None => (field, false),
        };
        all.insert(field.to_string());
        let rest = rest.trim_end().trim_end_matches(',');
        if !field_optional && !rest.ends_with('?') {
            required.insert(field.to_string());
        }
    }
    (all, required)
}

const KEYS: &str = r#"
local function keys(t)
	local k = {}
	for n in t do table.insert(k, tostring(n)) end
	table.sort(k)
	return table.concat(k, ",")
end
"#;

/// What the display layer's draw is told, as key lists.
const DISPLAY_HOOK: &str = r#"
return { api = 1, name = 'T', layers = {
	display = { events = { press = 1, result = 1, error = 1, show = 1, option = 1, mode = 1 }, pointer = true,
		draw = function(draw, frame)
			print("Frame=" .. keys(frame))
			print("Ctx=" .. keys(frame.ctx))
			print("Ctx.base=" .. keys(frame.ctx.base))
			print("Ctx.base.colors=" .. keys(frame.ctx.base.colors))
			print("Ctx.base.text=" .. keys(frame.ctx.base.text))
			print("Ctx.base.shape=" .. keys(frame.ctx.base.shape))
			print("Ctx.font=" .. keys(frame.ctx.font))
			print("pointer=" .. keys(frame.pointer))
			print("DisplayValue=" .. keys(frame.value))
			print("Glyph=" .. keys(frame.value.glyphs[1]))
			print("PreviousGlyph=" .. keys(frame.value.previous.glyphs[1]))
			print("DisplayGlyphs=" .. keys(frame.value.previous))
			print("change=" .. keys(frame.value.change))
			print("rect=" .. keys(frame.value.rect))
			for i, e in frame.events do print("Event" .. i .. "=" .. keys(e)) end
			print("n events=" .. #frame.events)
		end } } }
"#;

const KEYPAD_HOOK: &str = r#"
return { api = 1, name = 'T', layers = {
	keypad = { draw = function(draw, frame)
			print("Frame=" .. keys(frame))
			print("KeyCell=" .. keys(frame.keys[1]))
			print("rect=" .. keys(frame.keys[1].rect))
		end,
		place = function(key, frame) print("place KeyCell=" .. keys(key)) end } } }
"#;

fn log_of(name: &str, hook: &str, build: impl FnOnce(&Theme) -> Vec<String>) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("gmnb-shapes-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = Dir(dir);
    std::fs::write(d.0.join("theme.luau"), format!("{KEYS}\n{hook}")).unwrap();
    let theme = Theme::load(
        Source::folder("t", &d.0),
        Limits {
            load: Duration::from_secs(10),
            frame: Duration::from_secs(10),
            place: Duration::from_secs(10),
            ..Limits::default()
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let out = build(&theme);
    assert!(
        out.is_empty(),
        "{out:?} {:?} {:?} {:?}",
        theme.notes,
        theme.take_log(),
        theme.hooks()
    );
    theme.take_log()
}

fn parsed(log: &[String]) -> Vec<(String, BTreeSet<String>)> {
    log.iter()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| {
            (
                k.to_string(),
                v.split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect(),
            )
        })
        .collect()
}

fn check(d: &str, log: &[(String, BTreeSet<String>)], label: &str, ty: &str, union: bool) {
    let (all, required) = declared(d, ty);
    let found: Vec<&BTreeSet<String>> = log
        .iter()
        .filter(|(k, _)| k == label)
        .map(|(_, v)| v)
        .collect();
    assert!(!found.is_empty(), "no {label} in the log");
    // (A picture's and a module's `id` is the number the app knows it by:
    // "plus what the app needs", docs/theming-media.md.)
    let internal = |s: &String| s == "id" && matches!(ty, "Pixels" | "Module");
    let seen: BTreeSet<String> = found
        .iter()
        .flat_map(|s| s.iter().cloned())
        .filter(|s| !internal(s))
        .collect();
    let extra: Vec<&String> = seen.difference(&all).collect();
    assert!(
        extra.is_empty(),
        "{label}: the host hands {extra:?}, which {ty} doesn't declare"
    );
    if union {
        let never: Vec<&String> = all.difference(&seen).collect();
        assert!(
            never.is_empty(),
            "{label}: {ty} declares {never:?}, which no table had"
        );
    }
    for s in &found {
        let missing: Vec<&String> = required.difference(s).collect();
        assert!(
            missing.is_empty(),
            "{label}: {ty} says {missing:?} is always there, and a table lacks it: {s:?}"
        );
    }
}

fn event(kind: EventKind) -> Event {
    Event::at(kind, Page::Calculator, [1.0, 2.0, 30.0, 40.0])
}

#[test]
fn the_display_layers_tables_are_what_the_declarations_say() {
    let press = Event {
        source: Some(PressSource::Key),
        via: Some(Via::Pointer),
        action: Some(Action::Clear),
        key: Some((Some(3), KeyKind::Number)),
        ..event(EventKind::Press)
    };
    let result = Event {
        cause: Some(Cause::Equals),
        via: Some(Via::Keyboard),
        ..event(EventKind::Result)
    };
    let option = Event {
        option: Some(("palette".into(), OptionValue::Text("ember".into()))),
        ..event(EventKind::Option)
    };
    let rest = [
        event(EventKind::Error),
        event(EventKind::Show),
        event(EventKind::Mode),
    ];
    let glyphs = Glyphs {
        glyphs: vec![GlyphBox {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
        }],
        size: 20.0,
        rect: [0.0, 0.0, 10.0, 20.0],
    };
    let log = log_of("display", DISPLAY_HOOK, |theme| {
        let mut f = Frame::sized(300.0, 100.0);
        f.pointer = Some((5.0, 6.0));
        f.events = vec![(0.1, &press), (0.2, &result), (0.3, &option)]
            .into_iter()
            .chain(rest.iter().map(|e| (0.4, e)))
            .collect();
        f.value = Some(DisplayValue {
            readout: 1,
            version: 1,
            text: "1",
            glyphs: &glyphs,
            band: [0.0, 0.0, 300.0, 100.0],
            error: false,
            align_end: true,
            role: Role::Calculator,
            change: Some((ChangeKind::Typing, 0.1, 1)),
            previous: Some(&glyphs),
        });
        let ctx = Ctx {
            accent: Some([0.2, 0.4, 0.9]),
            ..Ctx::default()
        };
        match theme.draw(LayerKind::Display, &ctx, &f) {
            Ok(_) => vec![],
            Err(e) => vec![format!("{e:?}")],
        }
    });
    let log = parsed(&log);
    let d = declarations();
    check(&d, &log, "Frame", "Frame", false);
    check(&d, &log, "Ctx", "Ctx", true);
    let base: BTreeSet<String> = ["colors", "text", "shape", "text_scrim"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(
        log.iter().any(|(k, v)| k == "Ctx.base" && *v == base),
        "{log:?}"
    );
    check(&d, &log, "Ctx.base.colors", "BaseColors", true);
    check(&d, &log, "Ctx.base.text", "BaseText", true);
    check(&d, &log, "Ctx.base.shape", "Shape", false);
    check(&d, &log, "DisplayValue", "DisplayValue", true);
    check(&d, &log, "Glyph", "Glyph", false);
    check(&d, &log, "PreviousGlyph", "Glyph", false);
    check(&d, &log, "DisplayGlyphs", "DisplayGlyphs", true);
    // Every kind of event, each with what it carries; together every field.
    let events: Vec<(String, BTreeSet<String>)> = log
        .iter()
        .filter(|(k, _)| k.starts_with("Event"))
        .map(|(_, v)| ("Event".to_string(), v.clone()))
        .collect();
    assert_eq!(events.len(), 6, "{log:?}");
    check(&d, &events, "Event", "Event", true);
}

#[test]
fn the_keypad_layers_tables_are_what_the_declarations_say() {
    let cells = [KeyCell {
        id: Some(1),
        kind: KeyKind::Number,
        rect: [0.0, 0.0, 40.0, 40.0],
        row: 1,
        col: 2,
        radius: 4.0,
        enabled: true,
        hovered: false,
        pressed: false,
        checked: false,
    }];
    let log = log_of("keypad", KEYPAD_HOOK, |theme| {
        let mut f = Frame::sized(300.0, 300.0);
        f.keys = Some(Keys {
            pad: 1,
            layout: 1,
            cells: &cells,
        });
        match theme.draw(LayerKind::Keypad, &Ctx::default(), &f) {
            Ok(_) => vec![],
            Err(e) => vec![format!("{e:?}")],
        }
    });
    let log = parsed(&log);
    let d = declarations();
    check(&d, &log, "Frame", "Frame", false);
    check(&d, &log, "KeyCell", "KeyCell", true);
    check(&d, &log, "place KeyCell", "KeyCell", true);
}

/// A preview's table, the pictures' and a module's.
#[test]
fn the_previews_and_the_pictures_tables_are_what_the_declarations_say() {
    let dir = std::env::temp_dir().join(format!("gmnb-shapes2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = Dir(dir);
    // A module that exports a memory and nothing else.
    std::fs::write(
        d.0.join("m.wasm"),
        wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap(),
    )
    .unwrap();
    std::fs::write(
        d.0.join("theme.luau"),
        format!(
            "{KEYS}\n{}",
            r#"
local m = gmnb.module("m.wasm")
local px = gmnb.pixels(2, 2)
local p = m:picture()
return { api = 1, name = 'T',
	options = { { id = 'c', type = 'choice', label = 'C', default = 'a', choices = { { id = 'a', label = 'A' } },
		preview = function(draw, frame, choice)
			print("Preview=" .. keys(frame))
			print("Preview.ctx=" .. keys(frame.ctx))
			print("Pixels=" .. keys(px))
			print("ModulePicture=" .. keys(p))
			print("MPsize=" .. p.width .. "x" .. p.height)
			print("Module=" .. keys(m))
		end } },
	style = function(ctx) print("StyleCtx=" .. keys(ctx)) return {} end,
}"#
        ),
    )
    .unwrap();
    let mut theme = Theme::load_ready(Source::folder("t", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let ctx = Ctx {
        accent: Some([0.2, 0.4, 0.9]),
        ..Ctx::default()
    };
    theme.style(&ctx).unwrap();
    theme.preview(&theme.def.options[0], "a", &ctx).unwrap();
    let log = parsed(&theme.take_log());
    let dec = declarations();
    check(&dec, &log, "Preview", "Preview", true);
    check(&dec, &log, "Preview.ctx", "Ctx", true);
    check(&dec, &log, "StyleCtx", "Ctx", true);
    check(&dec, &log, "Pixels", "Pixels", true);
    check(&dec, &log, "Module", "Module", true);
    // A module's picture has its size by a metatable (not a key a loop
    // finds), and its two functions.
    let found = log.iter().find(|(k, _)| k == "ModulePicture").unwrap();
    eprintln!("module picture keys: {:?}", found.1);
}
