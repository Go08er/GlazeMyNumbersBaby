//! Round 0, area F: `draw:field`, `gmnb.ramp` and `gmnb.noise` fail with the
//! "removed in GMNB 0.4" message from every hook and every way of reaching
//! them: stored in a table, called through `pcall`, looked up by a string
//! (docs/theming.md, "Versions"; media.rs holds the plain cases).

use std::time::Duration;

use gmnb_theme::draw::Op;
use gmnb_theme::layer::{Failure, Frame, KeyCell, Keys, LayerKind};
use gmnb_theme::removed::{FIELD, NOISE, RAMP};
use gmnb_theme::theme::{OptionKind, Source, Theme};
use gmnb_theme::{Ctx, Limits, ThemeError};

fn patient() -> Limits {
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(20),
        frame: Duration::from_secs(20),
        place: Duration::from_secs(20),
        preview: Duration::from_secs(20),
        visible: Duration::from_secs(20),
        action: Duration::from_secs(20),
        ..Limits::default()
    }
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let dir = std::env::temp_dir().join(format!("gmnb-removed-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

fn load(d: &Dir, source: &str) -> Result<Theme, String> {
    std::fs::write(d.0.join("theme.luau"), source).unwrap();
    Theme::load(Source::folder("t", &d.0), patient()).map_err(|e| e.to_string())
}

/// The three calls: how each is written in a theme, and what it says.
const CALLS: [(&str, &str, &str); 3] = [
    ("gmnb.ramp", "{ colors = { '#000000', '#ffffff' } }", RAMP),
    ("gmnb.noise", "{ size = 8 }", NOISE),
    ("gmnb.noise", "", NOISE),
];

/// Every way a theme can reach `gmnb.ramp` or `gmnb.noise`, as statements:
/// `@F` is the function (`gmnb.ramp`), `@N` its name, `@A` its argument.
const WAYS: [&str; 12] = [
    "@F(@A)",
    "(@F)(@A)",
    "local t = { f = @F } t.f(@A)",
    "local t = { @F } t[1](@A)",
    "gmnb[@N](@A)",
    "local k = @N gmnb[k](@A)",
    "rawget(gmnb, @N)(@A)",
    "local f = @F f(@A)",
    "coroutine.wrap(@F)(@A)",
    "local ok, why = pcall(function() @F(@A) end) if not ok then error(why, 0) end",
    "select(1, @F(@A))",
    "table.pack(@F(@A))",
];

fn way(template: &str, f: &str, arg: &str) -> String {
    let name = f.strip_prefix("gmnb.").unwrap();
    let call = template
        .replace("@F", f)
        .replace("@N", &format!("'{name}'"))
        .replace("@A", arg);
    // (A statement that starts with a bracket continues the line before.)
    format!("local _ = 0; {call}")
}

/// At the top of the file, whichever way: the theme doesn't load, and the
/// error says it was removed.
#[test]
fn at_the_top_of_the_file_every_way_fails_the_load_with_the_message() {
    let d = dir("top");
    for (f, arg, said) in CALLS {
        for template in WAYS {
            let call = way(template, f, arg);
            let source = format!("{call}\nreturn {{ api = 1, name = 'T' }}");
            match load(&d, &source) {
                Ok(_) => panic!("{call}: loaded"),
                Err(e) => assert!(e.contains(said), "{call}: {e}"),
            }
        }
    }
}

/// Caught with `pcall`, `xpcall` or a coroutine's `resume`: the theme goes
/// on, as with any error, and the message is the same words.
#[test]
fn caught_the_theme_goes_on_with_the_same_words() {
    let d = dir("caught");
    for (f, arg, said) in CALLS {
        let arg = if arg.is_empty() { "nil" } else { arg };
        let source = format!(
            r#"
local ok1, why1 = pcall({f}, {arg})
local ok2, why2 = xpcall(function() return {f}({arg}) end, function(m) return 'h:' .. tostring(m) end)
local co = coroutine.create({f})
local ok3, why3 = coroutine.resume(co, {arg})
assert(not ok1 and not ok2 and not ok3)
assert(string.find(tostring(why1), 'removed in GMNB 0.4', 1, true), tostring(why1))
assert(string.find(tostring(why2), 'removed in GMNB 0.4', 1, true), tostring(why2))
assert(string.find(tostring(why3), 'removed in GMNB 0.4', 1, true), tostring(why3))
print(tostring(why1), '|', tostring(why3), '|', tostring(why2))
-- What the message says is the constant's, whatever way it came.
assert(string.find(tostring(why1), {said:?}, 1, true), tostring(why1))
return {{ api = 1, name = 'T' }}"#
        );
        if let Err(e) = load(&d, &source) {
            panic!("{f}: {e}");
        }
    }
}

fn at(time: f64) -> Frame<'static> {
    Frame {
        time,
        ..Frame::sized(400.0, 300.0)
    }
}

/// In a layer's `draw`, every way: each frame fails with the message (the
/// same words each time, so the app's one note), and after three the hook is
/// off. A theme that stored the function at the top calls it in the hook.
#[test]
fn in_a_draw_hook_every_way_fails_the_frame_the_same_each_time() {
    let d = dir("hook");
    for (f, arg, said) in CALLS {
        for template in WAYS {
            let call = way(template, f, arg);
            let source = format!(
                "local stored = {f}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\ndraw:rect(0, 0, 4, 4, '#ff0000')\n{call}\nend }} }} }}"
            );
            let theme = load(&d, &source).unwrap_or_else(|e| panic!("{call}: {e}"));
            let mut errors = Vec::new();
            for i in 0..3 {
                match theme.draw(LayerKind::Background, &Ctx::default(), &at(f64::from(i))) {
                    Err(Failure::Failed(ThemeError::Runtime { message, .. })) => {
                        errors.push(message)
                    }
                    other => panic!("{call}: {other:?}"),
                }
            }
            assert!(errors[0].contains(said), "{call}: {errors:?}");
            assert!(errors.iter().all(|e| *e == errors[0]), "{call}: {errors:?}");
            assert_eq!(
                theme
                    .draw(LayerKind::Background, &Ctx::default(), &at(9.0))
                    .err(),
                Some(Failure::Off),
                "{call}"
            );
            // Nothing noted by the draw API: the app's note is the hook's
            // own failure's, once.
            assert!(theme.take_draw_notes().is_empty(), "{call}");
        }
    }
    // The function stored at the top, called in the hook.
    let theme = load(
        &d,
        "local stored = gmnb.noise\nreturn { api = 1, name = 'T', layers = { background = { draw = function(draw, frame) stored({}) end } } }",
    )
    .unwrap();
    match theme.draw(LayerKind::Background, &Ctx::default(), &at(0.0)) {
        Err(Failure::Failed(ThemeError::Runtime { message, .. })) => {
            assert!(message.contains(NOISE), "{message}")
        }
        other => panic!("{other:?}"),
    }
}

/// `draw:field`, reached by its name looked up as a string, stored, called
/// through pcall: the same message, the same error each frame.
#[test]
fn draw_field_every_way() {
    let d = dir("field");
    let spec = "{ data = buffer.create(16), cols = 2, rows = 2, channels = 1, ramp = {} }";
    let ways = [
        format!("draw:field(0, 0, 40, 40, {spec})"),
        format!("draw.field(draw, 0, 0, 40, 40, {spec})"),
        format!("draw['field'](draw, 0, 0, 40, 40, {spec})"),
        format!("local m = 'fi' .. 'eld' draw[m](draw, 0, 0, 40, 40, {spec})"),
        format!("rawget(draw, 'field')(draw, 0, 0, 40, 40, {spec})"),
        format!("local t = {{ f = draw.field }} t.f(draw, 0, 0, 40, 40, {spec})"),
        "draw:field()".into(),
        "draw:field(nil, nil)".into(),
        format!(
            "local ok, why = pcall(draw.field, draw, 0, 0, 40, 40, {spec}) if not ok then error(why, 0) end"
        ),
        format!(
            "local ok, why = xpcall(draw.field, function(m) return m end, draw, 0, 0, 40, 40, {spec}) if not ok then error(why, 0) end"
        ),
        format!("for k, v in draw do if k == 'field' then v(draw, 0, 0, 40, 40, {spec}) end end"),
        format!(
            "for k, v in pairs(draw) do if k == 'field' then v(draw, 0, 0, 40, 40, {spec}) end end"
        ),
    ];
    for call in ways {
        let source = format!(
            "return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n{call}\nend }} }} }}"
        );
        let theme = load(&d, &source).unwrap_or_else(|e| panic!("{call}: {e}"));
        let mut errors = Vec::new();
        for i in 0..3 {
            match theme.draw(LayerKind::Background, &Ctx::default(), &at(f64::from(i))) {
                Err(Failure::Failed(ThemeError::Runtime { message, .. })) => errors.push(message),
                other => panic!("{call}: {other:?}"),
            }
        }
        assert!(errors[0].contains(FIELD), "{call}: {errors:?}");
        assert!(errors.iter().all(|e| *e == errors[0]), "{call}: {errors:?}");
    }
    // Caught: the rest of the hook draws, and nothing is noted.
    let theme = load(
        &d,
        "return { api = 1, name = 'T', layers = { background = { draw = function(draw, frame)
            local ok, why = pcall(draw.field, draw, 0, 0, 4, 4, {})
            assert(not ok and string.find(tostring(why), 'removed in GMNB 0.4', 1, true))
            draw:rect(0, 0, 4, 4, '#ff0000')
        end } } }",
    )
    .unwrap();
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &at(0.0))
        .unwrap();
    assert_eq!(drawn.list.ops.len(), 1);
    assert!(matches!(drawn.list.ops[0], Op::Rect { .. }));
}

/// In every other hook: `style` fails (its error), `visible` is true as when
/// any `visible` fails, an action and a preview fail with the message, a
/// `sound` hook the same, and a keypad's `place`.
#[test]
fn in_the_other_hooks() {
    let d = dir("others");
    let source = r#"
local stored = gmnb.noise
return {
	api = 1, name = 'T',
	options = {
		{ id = 'p', type = 'choice', label = 'P', default = 'a',
		  choices = { { id = 'a', label = 'A' } },
		  preview = function(draw, frame, choice) gmnb.ramp({ colors = { '#000000', '#ffffff' } }) end,
		  actions = { { label = 'Go', run = function(options, ctx) stored({}) end } } },
		{ id = 'v', type = 'toggle', label = 'V', default = true,
		  visible = function(options, ctx) gmnb.noise({}) return false end },
	},
	style = function(ctx) gmnb.noise({}) return {} end,
	sound = function(event, ctx) gmnb.ramp({ colors = { '#000000', '#ffffff' } }) end,
	layers = { keypad = {
		draw = function(draw, frame) draw:rect(0, 0, 4, 4, '#ff0000') end,
		place = function(key, frame) gmnb.noise({}) end,
	} },
}"#;
    let mut theme = load(&d, source).unwrap_or_else(|e| panic!("{e}"));
    let ctx = Ctx::default();
    // style
    match theme.style(&ctx) {
        Err(ThemeError::Runtime { message, .. }) => assert!(message.contains(NOISE), "{message}"),
        other => panic!("{:?}", other.map(|_| ())),
    }
    // visible: shown, as when any `visible` fails.
    let v = theme.def.options.iter().find(|o| o.id == "v").unwrap();
    assert!(theme.visible(v, &ctx));
    // preview
    let p = theme.def.options.iter().find(|o| o.id == "p").unwrap();
    match theme.preview(p, "a", &ctx) {
        Err(ThemeError::Runtime { message, .. }) => assert!(message.contains(RAMP), "{message}"),
        other => panic!("{other:?}"),
    }
    // an action
    let OptionKind::Choice { .. } = &p.kind else {
        panic!("a choice")
    };
    match theme.run_action(&p.actions[0], &ctx) {
        Err(ThemeError::Runtime { message, .. }) => assert!(message.contains(NOISE), "{message}"),
        other => panic!("{other:?}"),
    }
    // the keypad: `place` fails (the cells stay), the draw goes on.
    let cells = [KeyCell {
        id: Some(1),
        kind: gmnb_theme::events::KeyKind::Number,
        rect: [0.0, 0.0, 40.0, 40.0],
        row: 0,
        col: 0,
        radius: 4.0,
        enabled: true,
        hovered: false,
        pressed: false,
        checked: false,
    }];
    let mut frame = at(0.0);
    frame.keys = Some(Keys {
        pad: 1,
        layout: 1,
        cells: &cells,
    });
    let drawn = theme
        .draw(LayerKind::Keypad, &ctx, &frame)
        .unwrap_or_else(|e| panic!("{e:?}"));
    // One failure ends the frame's placing (the cells stay where they are);
    // the draw goes on.
    assert!(drawn.places.is_empty());
    assert_eq!(drawn.list.ops.len(), 1);
    // The hook that failed is struck as any is.
    let hooks = theme.hooks();
    assert!(
        hooks.contains(&("keypad.place".to_string(), 1, false)),
        "{hooks:?}"
    );
    // `sound`: the hook fails with the message, the same each time.
    let event = gmnb_theme::events::Event::at(
        gmnb_theme::events::EventKind::Press,
        gmnb_theme::events::Page::Calculator,
        [0.0, 0.0, 10.0, 10.0],
    );
    let mut said = Vec::new();
    for _ in 0..3 {
        match theme.sound_choice(&event, 0.0, &ctx) {
            Some(Err(ThemeError::Runtime { message, .. })) => said.push(message),
            other => panic!("{other:?}"),
        }
    }
    assert!(said[0].contains(RAMP), "{said:?}");
    assert!(said.iter().all(|m| *m == said[0]), "{said:?}");
    // After three, it is off.
    assert!(theme.sound_choice(&event, 0.0, &ctx).is_none());
    let _ = theme.take_draw_notes();
}
