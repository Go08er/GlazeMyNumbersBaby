//! The host's side of the theme contract (docs/directions.md §12.13): a
//! theme in Luau and one that is its `theme.wasm` alone each load, style,
//! draw and load again changed (what Reload does); a folder with both files
//! doesn't load; a `theme.wasm` importing what the host doesn't offer is
//! refused, and a module of a theme's importing anything is left out; what
//! a module's trap ends; what `frame.settled` is; which of the base look's
//! plates a theme's keys leave, what 0.4 drew that stays on a theme's own
//! colours, and the operators in a theme's own accent; the globals a theme's Luau has; and the upgrade
//! from 0.4 of a built-in theme's folder, one with a file that can't be read
//! for the moment, one made read-only, and one in a themes folder made
//! read-only, for which GMNB's own copy is served meanwhile; a theme GMNB
//! doesn't come with any more; and Aurora's options. The modules are made
//! byte by byte, as sandbox.rs makes its own.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use appcore::color;
use gmnb_theme::encoded::{NUMBER, STRING, TABLE};
use gmnb_theme::install::{self, Record};
use gmnb_theme::layer::{Failure, Frame, LayerKind};
use gmnb_theme::theme::{self, BUILT_IN, BuiltIn, Source, Theme};
use gmnb_theme::{Ctx, Engine, Given, Op, OptionValue, ThemeError, Tokens};

/// A folder of the test's own, gone when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("gmnb-contract-{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn put(&self, file: &str, bytes: impl AsRef<[u8]>) -> &Dir {
        std::fs::write(self.0.join(file), bytes).unwrap();
        self
    }

    fn source(&self) -> Source {
        Source::folder("t", &self.0)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The widths of the rectangles a layer drew.
fn widths(theme: &Theme, ctx: &Ctx) -> Vec<f32> {
    let drawn = match theme.draw(LayerKind::Background, ctx, &Frame::sized(200.0, 100.0)) {
        Ok(d) => d,
        Err(e) => panic!("{e:?}"),
    };
    drawn
        .list
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Rect { rect, .. } => Some(rect[2]),
            _ => None,
        })
        .collect()
}

/// A theme is loaded, styled light and dark in both directions and drawn;
/// then what Reload does: its file changed, loaded again, and what it gives
/// is the new one's.
fn lifecycle(dir: &Dir, write: impl Fn(&Dir, &str, f32)) {
    for (name, width) in [("First", 30.0), ("Second", 70.0)] {
        write(dir, name, width);
        let mut theme = Theme::load_ready(dir.source()).unwrap_or_else(|e| panic!("{e}"));
        assert!(theme.notes.is_empty(), "{name}: {:#?}", theme.notes);
        assert_eq!(theme.def.meta.name, name);
        for (dark, rtl) in [(false, false), (false, true), (true, true), (true, false)] {
            let ctx = Ctx {
                dark,
                rtl,
                ..Ctx::default()
            };
            let resolved = theme.style(&ctx).unwrap();
            assert!(resolved.notes.is_empty(), "{name}: {:#?}", resolved.notes);
            let gap = width / 10.0 + if rtl { 1.0 } else { 0.0 };
            assert_eq!(resolved.style.number("keys.gap"), gap, "{name}, rtl={rtl}");
            assert_eq!(widths(&theme, &ctx), [width], "{name}");
        }
        assert!(theme.take_draw_notes().is_empty(), "{name}");
    }
}

#[test]
fn a_luau_theme_loads_styles_draws_and_reloads() {
    let dir = Dir::new("luau");
    lifecycle(&dir, |dir, name, width| {
        dir.put(
            "theme.luau",
            format!(
                "return {{ api = 1, name = '{name}',
                   style = function(ctx)
                     assert(type(ctx.rtl) == 'boolean')
                     return {{ keys = {{ gap = {gap} + (if ctx.rtl then 1 else 0) }} }}
                   end,
                   layers = {{ background = {{ draw = function(draw, frame)
                     draw:rect(0, 0, {width}, 1, '#ffffff')
                   end }} }} }}",
                gap = width / 10.0
            ),
        );
    });
}

#[test]
fn desktop_and_explicit_sizes_grow_once_but_canvas_units_stay_put() {
    let dir = Dir::new("text-scale");
    dir.put(
        "theme.luau",
        br#"return { api = 1, name = 'Sizes',
        style = function(ctx) return {
            text = { body = { size = ctx.font.size } },
            panel = { result = { font = { size = 20 } } }
        } end,
        layers = { background = { draw = function(draw, frame)
            local w = draw:text_size("ab", nil)
            draw:rect(0, 0, w, 1, '#ffffff')
            draw:text("ab", 0, 0, nil, '#ffffff')
        end } }
    }"#,
    );
    let ctx = Ctx {
        font: ("Sans".into(), 16.0),
        ..Ctx::default()
    };
    let mut theme = Theme::load_ready(dir.source()).unwrap();
    let raw = theme.style(&ctx).unwrap().style.clone();
    let host = raw.reading_style(1.5);
    assert_eq!(host.font("window.font").unwrap().size, 24.0);
    assert_eq!(host.text("panel.result").unwrap().font.size, 30.0);
    for path in ["panel.tabs.item", "panel.memory_button"] {
        let height = raw.control(path).unwrap().min_height;
        assert_eq!(
            host.control(path).unwrap().min_height,
            (1.5 * height).ceil()
        );
        assert_eq!(
            raw.reading_style(2.0).control(path).unwrap().min_height,
            2.0 * height
        );
    }
    assert_eq!(theme.style(&ctx).unwrap().style, raw);
    // The headless measure gives two characters one em.
    assert_eq!(widths(&theme, &ctx), [16.0]);
    let draw = theme
        .draw(LayerKind::Background, &ctx, &Frame::sized(200.0, 100.0))
        .unwrap();
    assert!(matches!(draw.list.ops.last(), Some(Op::Text { font, .. }) if font.size == 16.0));
}

#[test]
fn a_wasm_theme_loads_styles_draws_and_reloads() {
    let dir = Dir::new("wasm");
    lifecycle(&dir, |dir, name, width| {
        dir.put("theme.wasm", theme_module(name, width, ("gmnb", "rect")));
    });
}

/// A folder with both `theme.luau` and `theme.wasm` is neither theme.
#[test]
fn a_folder_with_both_files_does_not_load() {
    let dir = Dir::new("both");
    dir.put("theme.luau", "return { api = 1, name = 'Luau' }")
        .put("theme.wasm", theme_module("Wasm", 10.0, ("gmnb", "rect")));
    match Theme::load(dir.source()) {
        Ok(_) => panic!("loaded"),
        Err(e) => assert!(
            e.to_string().contains("has both theme.luau and theme.wasm"),
            "{e}"
        ),
    }
}

/// A `theme.wasm` importing anything but what `gmnb` offers is refused:
/// the theme loads from its table, with one note, the module's, and none
/// of its hooks runs.
#[test]
fn a_theme_wasm_importing_from_outside_gmnb_is_refused() {
    for (module, name) in [("env", "rect"), ("gmnb", "fopen")] {
        let dir = Dir::new("refused");
        dir.put("theme.wasm", theme_module("Refused", 10.0, (module, name)));
        let mut theme = Theme::load_ready(dir.source()).unwrap();
        assert_eq!(theme.def.meta.name, "Refused");
        let notes: Vec<_> = theme
            .notes
            .list
            .iter()
            .map(|n| (&*n.path, &*n.message))
            .collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].0, "theme.wasm");
        assert!(
            notes[0].1.contains(&format!("imports {module}.{name}"))
                && notes[0].1.contains("only functions the host offers"),
            "{notes:?}"
        );
        assert!(theme.def.style.is_none());
        let ctx = Ctx::default();
        assert_eq!(theme.style(&ctx).unwrap().style.number("keys.gap"), {
            let base = gmnb_theme::Style::base(&ctx);
            base.number("keys.gap")
        });
        assert!(matches!(
            theme.draw(LayerKind::Background, &ctx, &Frame::sized(10.0, 10.0)),
            Err(Failure::Off)
        ));
    }
}

/// A module a theme names (`gmnb.module`) may import nothing, not even
/// from `gmnb`: one that does is left out, said so, and its calls give
/// nothing; the theme's other module is there.
#[test]
fn a_themes_module_importing_anything_is_left_out() {
    let dir = Dir::new("compute");
    dir.put("ok.wasm", bump_module(None))
        .put("env.wasm", bump_module(Some(("env", "f"))))
        .put("gmnb.wasm", bump_module(Some(("gmnb", "rect"))))
        .put(
            "theme.luau",
            r#"
            local ok, env, gm = gmnb.module("ok.wasm"), gmnb.module("env.wasm"), gmnb.module("gmnb.wasm")
            return { api = 1, name = "T", layers = { background = { draw = function(draw)
                assert(ok:call("bump") == 1)
                assert(select('#', env:call("bump")) == 0 and select('#', gm:call("bump")) == 0)
                draw:rect(0, 0, 5, 1, '#ffffff')
            end } } }
            "#,
        );
    let theme = Theme::load_ready(dir.source()).unwrap();
    assert_eq!(widths(&theme, &Ctx::default()), [5.0]);
    let mut said: Vec<String> = theme.notes.list.iter().map(|n| n.to_string()).collect();
    said.extend(theme.take_draw_notes().into_iter().map(|n| n.to_string()));
    for part in [
        "env.wasm: imports env.f: a theme's module may import nothing",
        "gmnb.wasm: imports gmnb.rect: a theme's module may import nothing",
        "env.wasm was left out",
    ] {
        assert!(
            said.iter().any(|n| n.contains(part)),
            "no {part:?} in {said:#?}"
        );
    }
    assert!(!said.iter().any(|n| n.contains("ok.wasm")), "{said:#?}");
}

/// A trap in a module fails the hook that met it, and switches nothing off:
/// a module the theme names keeps its memory, and a `theme.wasm` starts
/// afresh at its next call.
#[test]
fn a_modules_trap_fails_its_hook_alone() {
    // The third count: the memory kept (1, 2 as it trapped, 3), or anew.
    for (own, third) in [(false, 3.0), (true, 1.0)] {
        let dir = Dir::new("trap");
        if own {
            dir.put("theme.wasm", counting_module("draw_background", true));
        } else {
            dir.put("m.wasm", counting_module("count", false)).put(
                "theme.luau",
                "local m = gmnb.module('m.wasm')
                 return { api = 1, name = 'T', layers = { background = {
                   draw = function() return m:call('count') end } } }",
            );
        }
        let theme = Theme::load_ready(dir.source()).unwrap();
        let frame = Frame::sized(10.0, 10.0);
        let counts =
            [(); 3].map(
                |()| match theme.draw(LayerKind::Background, &Ctx::default(), &frame) {
                    Ok(drawn) => drawn.again,
                    Err(Failure::Failed(ThemeError::Runtime { .. })) => None,
                    Err(e) => panic!("{e:?}"),
                },
            );
        assert_eq!(counts, [Some(1.0), None, Some(third)], "own: {own}");
        assert!(!theme.is_dead());
    }
}

/// `frame.settled` is still told, to a theme in Luau and to a module (its
/// field 5), and is false: nothing settles since 0.5, and a theme that
/// stands still while it is true (0.4.2's Dapple and Glaze) never does.
#[test]
fn a_frame_is_never_settled() {
    let luau = Dir::new("settled-luau");
    luau.put(
        "theme.luau",
        "return { api = 1, name = 'S', layers = { background = {
           draw = function(_, frame) return if frame.settled == false then 0 else 1 end } } }",
    );
    // draw_background gives frame_number(5).
    let wasm = Dir::new("settled-wasm");
    wasm.put(
        "theme.wasm",
        module(&[
            (
                1,
                vector(&[vec![0x60, 1, I32, 1, F64], vec![0x60, 0, 1, F64]]),
            ),
            (2, vector(&[import("gmnb", "frame_number", 0)])),
            (3, vector(&[vec![1]])),
            (
                7,
                vector(&[[counted(b"draw_background"), vec![0, 1]].concat()]),
            ),
            (10, vector(&[counted(&[0, 0x41, 5, 0x10, 0, END])])),
            theme_section("S"),
        ]),
    );
    for dir in [luau, wasm] {
        let theme = Theme::load_ready(dir.source()).unwrap_or_else(|e| panic!("{e}"));
        let frame = Frame::sized(10.0, 10.0);
        let drawn = match theme.draw(LayerKind::Background, &Ctx::default(), &frame) {
            Ok(drawn) => drawn,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(drawn.again, Some(0.0), "{}", dir.0.display());
    }
}

/// The base look's plates under the keys stay out of the way of a theme's
/// own keys: a class it gives a background, a clear one or none at all
/// (`{}`) included, has no plate; the rest keep theirs, and one it writes
/// itself it gets.
#[test]
fn a_key_class_with_its_own_background_has_no_plate() {
    for (keys, plates) in [
        ("", [true, true, true]),
        (
            "number = { color = '#ff0000', radius = 4 }",
            [true, true, true],
        ),
        ("equals = { background = '#102030' }", [true, true, true]),
        ("number = { background = '#102030' }", [true, false, true]),
        ("func = { background = {} }", [false, true, true]),
        (
            "func = { background = gmnb.transparent }",
            [false, true, true],
        ),
        (
            "func = { background = '#102030' }, number = { background = '#102030' },
             operator = { background = '#102030' }",
            [false, false, false],
        ),
        (
            "number = { background = {} }, plates = { number = '#102030' }",
            [true, true, true],
        ),
    ] {
        let dir = Dir::new("plates");
        let source = format!(
            "return {{ api = 1, name = 'T',
               style = function() return {{ keys = {{ {keys} }} }} end }}"
        );
        dir.put("theme.luau", source);
        let mut theme = Theme::load_ready(dir.source()).unwrap();
        let resolved = theme.style(&Ctx::default()).unwrap();
        assert!(resolved.notes.is_empty(), "{keys}: {:#?}", resolved.notes);
        let has = ["under", "number", "operator"].map(|p| {
            !resolved
                .style
                .fill(&format!("keys.plates.{p}"))
                .0
                .is_empty()
        });
        assert_eq!(has, plates, "{keys}");
    }
}

/// Function labels have to read both on the keypad and in a flyout.
/// A theme of 0.4 could rely on the tile by changing its colour or by
/// painting behind it. A clear key fill still leaves the label bare.
#[test]
fn a_function_key_keeps_its_tile_where_a_theme_relies_on_it() {
    let layer = "layers = { background = { draw = function() end } }";
    for (style, layers, tile) in [
        ("", "", false),
        ("colors = { bg = '#10131c' }", "", true),
        ("colors = { surface2 = '#24406e' }", "", true),
        ("window = { background = '#10131c' }", "", true),
        ("popover = { background = '#10131c' }", "", true),
        ("keys = { plates = { under = '#10131c' } }", "", true),
        ("", layer, true),
        ("keys = { func = { background = {} } }", layer, false),
    ] {
        let dir = Dir::new("function-tiles");
        let source = format!(
            "return {{ api = 1, name = 'T', style = function() return {{ {style} }} end, {layers} }}"
        );
        dir.put("theme.luau", source);
        let mut theme = Theme::load_ready(dir.source()).unwrap();
        let resolved = theme.style(&Ctx::default()).unwrap();
        assert!(resolved.notes.is_empty(), "{style}: {:#?}", resolved.notes);
        let expected = if tile {
            resolved.style.tokens.colors.surface2
        } else {
            gmnb_theme::types::TRANSPARENT
        };
        for key in ["keys.func", "keys.short.func"] {
            let func = resolved.style.control(key).unwrap();
            assert_eq!(
                func.background.as_color(),
                Some(expected),
                "{key}: {style} {layers}"
            );
        }
    }
}

/// A theme that gives the accent alone has the operators' signs in it, and
/// they read on their rail, whatever the desktop's accent is; one that names
/// `accent_text` has that.
#[test]
fn the_operators_are_in_a_themes_own_accent() {
    for (dark, more, own) in [
        (false, "", None),
        (true, "", None),
        (false, ", accent_text = '#7a1f3d'", Some(0x7a1f3d)),
    ] {
        let dir = Dir::new("accent-alone");
        dir.put(
            "theme.luau",
            format!(
                "return {{ api = 1, name = 'T', style = function() return {{ \
                 colors = {{ accent = '#2f9e4f'{more} }} }} end }}"
            ),
        );
        let ctx = Ctx {
            dark,
            accent: Some(color::hex(0x3b6fd8)),
            ..Ctx::default()
        };
        let mut theme = Theme::load_ready(dir.source()).unwrap();
        let resolved = theme.style(&ctx).unwrap();
        assert!(resolved.notes.is_empty(), "{:#?}", resolved.notes);
        let [r, g, b, _] = resolved.style.control("keys.operator").unwrap().color;
        let sign = [r, g, b];
        if let Some(own) = own {
            assert_eq!(sign, color::hex(own));
            continue;
        }
        let hue = |c| color::to_hsl(c).0;
        let off = hue(sign) - hue(color::hex(0x2f9e4f));
        assert!(off.abs() < 2.0, "dark={dark}: {sign:?}");
        let c = &resolved.style.tokens.colors;
        let [r, g, b, _] = appcore::palette::rail(dark, c.bg, c.accent);
        assert!(color::contrast(sign, [r, g, b]) >= 4.99, "dark={dark}");
    }
}

/// A theme with backgrounds of its own has signs in the desktop's accent that
/// read there, whether it gives that accent or none, or the `accent_text` it
/// names; on the base look's, they are the base look's.
#[test]
fn the_operators_read_on_a_themes_own_background() {
    let ctx = Ctx::default();
    let accent = "accent = ctx.base.colors.accent";
    let dark = "bg = '#333333', surface = '#333333'";
    for own in [accent, dark, &format!("{accent}, {dark}")] {
        let dir = Dir::new("accent-as-it-was");
        dir.put(
            "theme.luau",
            format!(
                "return {{ api = 1, name = 'T', style = function(ctx) return {{ \
                 colors = {{ {own} }} }} end }}"
            ),
        );
        let mut theme = Theme::load_ready(dir.source()).unwrap();
        let resolved = theme.style(&ctx).unwrap();
        assert!(resolved.notes.is_empty(), "{:#?}", resolved.notes);
        let c = &resolved.style.tokens.colors;
        if own == accent {
            assert_eq!(c.accent_text, Tokens::base(&ctx).colors.accent_text);
        }
        let solid = |[r, g, b, _]: [f32; 4]| [r, g, b];
        let sign = solid(resolved.style.control("keys.operator").unwrap().color);
        let rail = solid(appcore::palette::rail(ctx.dark, c.bg, c.accent));
        let contrast = color::contrast(sign, rail);
        assert!(contrast >= 4.99, "{own}: {contrast}");
    }
}

/// Nothing but its fill tells which of History and Memory is open. A theme
/// of 0.4 could colour the panel and rely on the accent to show it.
#[test]
fn the_chosen_tab_keeps_the_accent_on_a_themes_own_panel() {
    for (style, accent) in [
        ("", false),
        ("colors = { accent = '#d83b6f' }", false),
        ("colors = { bg = '#10131c' }", false),
        ("colors = { surface = '#24406e' }", true),
        ("colors = { surface2 = '#24406e' }", true),
        ("panel = { background = '#24406e' }", true),
        ("panel = { sheet = { background = '#24406e' } }", true),
        (
            "panel = { tabs = { item = { background = '#24406e' } } }",
            true,
        ),
    ] {
        let dir = Dir::new("chosen-tab");
        dir.put(
            "theme.luau",
            format!(
                "return {{ api = 1, name = 'T', style = function() return {{ {style} }} end }}"
            ),
        );
        let mut theme = Theme::load_ready(dir.source()).unwrap();
        let resolved = theme.style(&Ctx::default()).unwrap();
        assert!(resolved.notes.is_empty(), "{style}: {:#?}", resolved.notes);
        let c = &resolved.style.tokens.colors;
        let (fill, text) = if accent {
            (c.accent, c.on_accent)
        } else {
            (c.surface2, c.fg)
        };
        let chosen = &resolved.style.control("panel.tabs.item").unwrap().checked;
        let expected = gmnb_theme::types::State::filled(fill, text);
        assert_eq!(*chosen, expected, "{style}");
    }

    // The theme's own tab still comes first.
    let dir = Dir::new("chosen-tab-own");
    dir.put(
        "theme.luau",
        "return { api = 1, name = 'T', style = function() return {
            panel = { background = '#24406e', tabs = { item = { checked = { background = '#ffffff' } } } },
        } end }",
    );
    let mut theme = Theme::load_ready(dir.source()).unwrap();
    let item = theme
        .style(&Ctx::default())
        .unwrap()
        .style
        .control("panel.tabs.item")
        .unwrap();
    let own = item
        .checked
        .background
        .as_ref()
        .and_then(|fill| fill.as_color());
    assert_eq!(own, Some(gmnb_theme::types::WHITE));
}

/// What a theme's Luau has, besides the API's own globals: the list
/// `lib.rs` gives, and no more.
#[test]
fn the_globals_left() {
    let e = Engine::new().unwrap();
    let names = e
        .load(
            "=globals",
            "local out = {}
             for k in pairs(_G) do out[#out + 1] = k end
             table.sort(out)
             return table.concat(out, ' ')",
        )
        .unwrap();
    assert_eq!(
        names.as_str(),
        Some(
            "_G _VERSION assert bit32 buffer collectgarbage coroutine error gcinfo \
             getmetatable ipairs math next os pairs pcall print rawequal rawget rawlen \
             rawset select setmetatable string table tonumber tostring type typeof \
             unpack utf8 vector xpcall"
        )
    );
    let os = e
        .load(
            "=os",
            "local out = {}
             for k in pairs(os) do out[#out + 1] = k end
             table.sort(out)
             return table.concat(out, ' ')",
        )
        .unwrap();
    assert_eq!(os.as_str(), Some("clock date difftime time"));
    let count = e.load("=gc", "return collectgarbage('count')").unwrap();
    assert!(matches!(count.given(), Given::Number(_)));
    for opt in ["collect", "stop", "step", "restart"] {
        assert!(
            e.load("=gc", format!("collectgarbage('{opt}')")).is_err(),
            "{opt}"
        );
    }
}

// ---- The upgrade from 0.4 ------------------------------------------------------

/// A built-in Swirls as 0.4.0 carried one, in shape: a `theme.luau` that
/// isn't this GMNB's (0.4.1 changed it), short, and its credit.
const SWIRLS_0_4_0: BuiltIn = BuiltIn {
    id: "swirls",
    retired: false,
    source: Some("return { api = 1, name = 'Swirls' }\n"),
    files: &[(
        "credits/ColorMix.txt",
        include_bytes!("../../../apps/gmnb/themes/swirls/credits/ColorMix.txt"),
    )],
};

/// A folder 0.4.0 wrote and recorded, still as it was written, is replaced
/// by this GMNB's theme; a copy of it the user changed is theirs, and kept
/// as it is. Both load.
#[test]
fn a_built_in_theme_from_0_4_is_updated_and_a_changed_copy_is_kept() {
    let swirls = BUILT_IN.iter().find(|b| b.id == "swirls").unwrap();
    for changed in [false, true] {
        let dir = Dir::new("upgrade");
        let themes = dir.0.join("themes");
        let then = install::install(&themes, &[SWIRLS_0_4_0], &Record::new());
        assert_eq!(then.written, ["swirls"]);
        let file = themes.join("swirls/theme.luau");
        if changed {
            let mine = format!("{}-- mine\n", SWIRLS_0_4_0.source.unwrap());
            std::fs::write(&file, mine).unwrap();
        }
        let pass = install::install(&themes, &BUILT_IN, &then.record);
        assert!(
            pass.failed.is_empty() && pass.embedded.is_empty(),
            "{pass:?}"
        );
        assert_eq!(pass.written, ["aurora", "dapple", "glaze"], "{pass:?}");
        let loaded = Theme::load_ready(Source::folder("swirls", &themes.join("swirls")));
        let theme = loaded.unwrap_or_else(|e| panic!("{e}"));
        assert!(theme.notes.is_empty(), "{:#?}", theme.notes);
        if changed {
            assert!(pass.updated.is_empty(), "{pass:?}");
            assert!(
                std::fs::read_to_string(&file)
                    .unwrap()
                    .ends_with("-- mine\n")
            );
            assert!(!themes.join("swirls/paint.wasm").exists());
        } else {
            assert_eq!(pass.updated, ["swirls"], "{pass:?}");
            assert!(install::is_as_carried(&themes.join("swirls"), swirls));
        }
    }
}

/// A file made unreadable (`chmod 000`), readable again when dropped:
/// before the test's folder goes, an assert failing or not.
struct Unreadable(PathBuf);

impl Unreadable {
    fn new(file: PathBuf) -> Unreadable {
        set_mode(&file, 0o000);
        Unreadable(file)
    }
}

impl Drop for Unreadable {
    fn drop(&mut self) {
        set_mode(&self.0, 0o644);
    }
}

fn set_mode(file: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Each path in `dir` with its mode and, for a file, its bytes: read
/// without following a link, a file that can't be read by its mode alone.
fn listing(dir: &std::path::Path) -> Vec<(String, u32, Option<Vec<u8>>)> {
    use std::os::unix::fs::PermissionsExt;
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(at) = todo.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let name = path.strip_prefix(dir).unwrap().display().to_string();
            let bytes = meta.is_file().then(|| std::fs::read(&path).ok()).flatten();
            if meta.is_dir() {
                todo.push(path);
            }
            out.push((name, meta.permissions().mode(), bytes));
        }
    }
    out.sort();
    out
}

/// A folder 0.4.0 wrote and recorded, still as it was written, with a file
/// that can't be read for the moment, is left as it is, its record too,
/// and the pass says so: it isn't taken as the user's. Once the file can
/// be read, the next start replaces it with this GMNB's theme. (Astra's
/// nineteenth review: it was recorded as the user's, and never updated.)
#[test]
fn a_built_in_folder_from_0_4_that_cant_be_read_is_updated_once_it_can() {
    let swirls = BUILT_IN.iter().find(|b| b.id == "swirls").unwrap();
    let dir = Dir::new("unreadable");
    let themes = dir.0.join("themes");
    let folder = themes.join("swirls");
    let then = install::install(&themes, &[SWIRLS_0_4_0], &Record::new());
    assert_eq!(then.written, ["swirls"]);
    let unreadable = Unreadable::new(folder.join("credits/ColorMix.txt"));
    // (Root reads it all the same: there is nothing to test then.)
    if std::fs::read(&unreadable.0).is_ok() {
        return;
    }
    let before = listing(&folder);

    let pass = install::install(&themes, &BUILT_IN, &then.record);
    assert_eq!(
        pass.record.get("swirls"),
        then.record.get("swirls"),
        "{pass:?}"
    );
    let named = folder.display().to_string();
    assert!(
        pass.failed.iter().any(|line| line.contains(&named)),
        "{pass:?}"
    );
    assert!(pass.updated.is_empty(), "{pass:?}");
    assert_eq!(listing(&folder), before);
    // Meanwhile GMNB's own copy stands in for it, listed once.
    assert!(pass.embedded.iter().any(|id| id == "swirls"), "{pass:?}");
    assert_eq!(swirls_served(&themes, &pass.embedded), [None]);

    drop(unreadable);
    let next = install::install(&themes, &BUILT_IN, &pass.record);
    assert!(next.failed.is_empty(), "{next:?}");
    assert_eq!(next.updated, ["swirls"], "{next:?}");
    assert_eq!(next.record["swirls"], install::digest(swirls));
    assert!(install::is_as_carried(&folder, swirls));
    assert_eq!(
        swirls_served(&themes, &next.embedded),
        [Some(folder.clone())]
    );
}

/// Where each theme with Swirls' id that `discover` lists, with
/// `embedded`, is served from: its folder, or `None` for GMNB's own copy.
fn swirls_served(themes: &std::path::Path, embedded: &[String]) -> Vec<Option<PathBuf>> {
    gmnb_theme::theme::discover(Some(themes), embedded, None)
        .iter()
        .filter(|s| s.id == "swirls")
        .map(|s| s.dir().map(PathBuf::from))
        .collect()
}

/// The folder `0` made read-only (`0555`); when dropped, it and any
/// folder GMNB left beside it as `.gmnb-old-…` are writable again, before
/// the test's folder goes, an assert failing or not.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(folder: PathBuf) -> ReadOnly {
        set_mode(&folder, 0o555);
        ReadOnly(folder)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let writable = |p: &std::path::Path| {
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
        };
        writable(&self.0);
        let Some(themes) = self.0.parent() else {
            return;
        };
        for entry in std::fs::read_dir(themes).into_iter().flatten().flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(".gmnb-old-")
            {
                writable(&entry.path());
            }
        }
    }
}

/// A folder 0.4.0 wrote and recorded, still as it was written, but made
/// read-only (`0555`) in a themes folder GMNB may write, is replaced with
/// this GMNB's theme and recorded. The old folder, which GMNB can't mark
/// or remove, may stay behind under its hidden name, which no list shows.
/// (Astra's twentieth review: marking the old folder failed, and the old
/// Swirls was put back at every start.)
#[test]
fn a_built_in_folder_from_0_4_made_read_only_is_updated() {
    let swirls = BUILT_IN.iter().find(|b| b.id == "swirls").unwrap();
    let dir = Dir::new("read-only");
    let themes = dir.0.join("themes");
    let folder = themes.join("swirls");
    let then = install::install(&themes, &[SWIRLS_0_4_0], &Record::new());
    assert_eq!(then.written, ["swirls"]);
    let read_only = ReadOnly::new(folder.clone());
    // (Root writes in it all the same: there is nothing to test then.)
    let probe = read_only.0.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        let _ = std::fs::remove_file(&probe);
        return;
    }

    let pass = install::install(&themes, &BUILT_IN, &then.record);
    assert_eq!(pass.updated, ["swirls"], "{pass:?}");
    assert_eq!(pass.record["swirls"], install::digest(swirls), "{pass:?}");
    assert!(install::is_as_carried(&folder, swirls));
    assert_eq!(
        swirls_served(&themes, &pass.embedded),
        [Some(folder.clone())]
    );
    // Listed: the built-in themes' folders and Swirls', and nothing left
    // beside them.
    let listed: Vec<_> = gmnb_theme::theme::discover(Some(&themes), &pass.embedded, None)
        .iter()
        .map(|s| (s.id.clone(), s.dir().map(PathBuf::from)))
        .collect();
    let built_in: Vec<_> = BUILT_IN
        .iter()
        .filter(|b| !b.retired || b.id == "swirls")
        .map(|b| (b.id.to_string(), Some(themes.join(b.id))))
        .collect();
    assert_eq!(listed, built_in);
    for entry in std::fs::read_dir(&themes).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            BUILT_IN.iter().any(|b| b.id == name)
                || name.starts_with(".gmnb-old-") && !gmnb_theme::theme::valid_id(&name),
            "{name}"
        );
    }
}

/// A folder 0.4.0 wrote and recorded, still as it was written, in a themes
/// folder made read-only (`0555`; a full disk ends the same way): it
/// can't be replaced, so it is left as it is, its record too, the pass
/// says so, and GMNB's own copy of the theme is served for the run in its
/// place, listed once. Once the themes folder can be written, the next
/// start replaces it, and the folder is served. (Astra's twenty-first
/// review: the old Swirls was served, which may not load in this GMNB.)
#[test]
fn a_built_in_folder_from_0_4_that_cant_be_replaced_stands_in_gmnbs_own_copy() {
    let swirls = BUILT_IN.iter().find(|b| b.id == "swirls").unwrap();
    let dir = Dir::new("read-only-themes");
    let themes = dir.0.join("themes");
    let folder = themes.join("swirls");
    let then = install::install(&themes, &[SWIRLS_0_4_0], &Record::new());
    assert_eq!(then.written, ["swirls"]);
    let before = listing(&folder);
    let read_only = ReadOnly::new(themes.clone());
    // (Root writes in it all the same: there is nothing to test then.)
    let probe = themes.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        let _ = std::fs::remove_file(&probe);
        return;
    }

    let pass = install::install(&themes, &BUILT_IN, &then.record);
    assert_eq!(
        pass.record.get("swirls"),
        then.record.get("swirls"),
        "{pass:?}"
    );
    let named = folder.display().to_string();
    assert!(
        pass.failed
            .iter()
            .any(|line| line.contains(&named) && line.contains("own copy")),
        "{pass:?}"
    );
    assert!(pass.embedded.iter().any(|id| id == "swirls"), "{pass:?}");
    assert!(pass.updated.is_empty(), "{pass:?}");
    assert_eq!(listing(&folder), before);
    assert_eq!(swirls_served(&themes, &pass.embedded), [None]);

    drop(read_only);
    let next = install::install(&themes, &BUILT_IN, &pass.record);
    assert!(next.failed.is_empty(), "{next:?}");
    assert_eq!(next.updated, ["swirls"], "{next:?}");
    assert_eq!(next.record["swirls"], install::digest(swirls));
    assert!(install::is_as_carried(&folder, swirls));
    assert_eq!(
        swirls_served(&themes, &next.embedded),
        [Some(folder.clone())]
    );
}

// ---- Themes GMNB came with, and Aurora's options --------------------------------

/// Sprinkles and Swirls, which GMNB came with up to 0.4.1, are nobody's who
/// hasn't got them: a start doesn't write them, *Restore built-in themes*
/// neither offers nor writes them, and one that was deleted stays so. A
/// folder of theirs as the last GMNB that came with them wrote it stays, to
/// the byte, is listed after the built-in themes, and loads.
#[test]
fn a_theme_gmnb_no_longer_comes_with_stays_and_is_never_written() {
    let come_with = ["aurora", "dapple", "glaze"];
    let retired: Vec<&BuiltIn> = BUILT_IN.iter().filter(|b| b.retired).collect();
    let ids: Vec<&str> = retired.iter().map(|b| b.id).collect();
    assert_eq!(ids, ["sprinkles", "swirls"]);

    // Someone new.
    let dir = Dir::new("retired-new");
    let themes = dir.0.join("themes");
    assert_eq!(install::missing(&themes, &BUILT_IN), come_with);
    let pass = install::install(&themes, &BUILT_IN, &Record::new());
    assert_eq!(pass.written, come_with, "{pass:?}");
    assert!(install::missing(&themes, &BUILT_IN).is_empty());
    std::fs::remove_dir_all(themes.join("glaze")).unwrap();
    let back = install::restore(&themes, &BUILT_IN, &pass.record);
    assert_eq!(back.written, ["glaze"], "{back:?}");
    for id in &ids {
        assert!(!themes.join(id).exists(), "{id}");
        assert!(!back.record.contains_key(*id), "{id}");
    }

    // Someone who had them from the GMNB before, and deleted Sprinkles.
    let before: Vec<BuiltIn> = retired
        .iter()
        .map(|b| BuiltIn {
            id: b.id,
            retired: false,
            source: b.source,
            files: b.files,
        })
        .collect();
    let dir = Dir::new("retired-had");
    let themes = dir.0.join("themes");
    let had = install::install(&themes, &before, &Record::new());
    assert_eq!(had.written, ids, "{had:?}");
    std::fs::remove_dir_all(themes.join("sprinkles")).unwrap();
    let swirls = listing(&themes.join("swirls"));
    for pass in [
        install::install(&themes, &BUILT_IN, &had.record),
        install::restore(&themes, &BUILT_IN, &had.record),
    ] {
        assert!(
            pass.updated.is_empty() && pass.failed.is_empty() && pass.embedded.is_empty(),
            "{pass:?}"
        );
        assert!(!themes.join("sprinkles").exists());
        assert_eq!(listing(&themes.join("swirls")), swirls);
        assert_eq!(pass.record["swirls"], had.record["swirls"]);
    }
    let listed: Vec<String> = gmnb_theme::theme::discover(Some(&themes), &[], None)
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(listed, ["aurora", "dapple", "glaze", "swirls"]);
    let loaded = Theme::load_ready(Source::folder("swirls", &themes.join("swirls")));
    let theme = loaded.unwrap_or_else(|e| panic!("{e}"));
    assert!(theme.notes.is_empty(), "{:#?}", theme.notes);
}

/// Aurora takes every option a GMNB before saved for it, and has no other;
/// in a new profile, which has none saved, it has its own defaults.
#[test]
fn aurora_takes_the_options_saved_for_the_one_before() {
    let theme = Theme::load_ready(Source::built_in("aurora").unwrap()).unwrap();
    let text = |s: &str| OptionValue::Text(s.into());
    for palette in [
        "aurora", "ember", "abyss", "orchard", "graphite", "system", "custom",
    ] {
        let saved = BTreeMap::from([
            ("living".to_string(), OptionValue::Bool(false)),
            ("palette".to_string(), text(palette)),
            ("primary".to_string(), text("#336699")),
            ("secondary".to_string(), text("#aabbcc")),
        ]);
        assert_eq!(theme::complete_options(&theme.def.options, &saved), saved);
    }
    let default = theme::complete_options(&theme.def.options, &BTreeMap::new());
    let own = [
        ("living", OptionValue::Bool(true)),
        ("palette", text("aurora")),
        ("primary", text("#7c4dff")),
        ("secondary", text("#ff6fb5")),
    ];
    assert_eq!(default, own.map(|(id, v)| (id.to_string(), v)).into());
}

/// A slider's saved number is told the theme on a step of `step`; with
/// `fine`, on one of `fine` where that is nearer, so that a number typed
/// between two steps survives a restart, and every step of the slider with
/// it, though `fine` doesn't divide `step`. A `fine` that can't be used is
/// noted, and `step` counts.
#[test]
fn a_sliders_number_is_on_its_step_or_its_fine() {
    let dir = Dir::new("fine");
    dir.put(
        "theme.luau",
        r#"
local function slider(id, step, fine)
	return { id = id, type = "slider", label = id, min = 0, max = 1, step = step, fine = fine }
end
return {
	api = 1,
	name = "Fine",
	options = {
		slider("plain", 0.05),
		slider("fine", 0.05, 0.01),
		slider("odd", 0.05, 0.03),
		slider("any"),
		slider("zero", 0.05, 0),
		slider("negative", 0.05, -0.01),
		slider("large", 0.05, 0.1),
		slider("word", 0.05, "x"),
		slider("stepless", nil, 0.01),
	},
}
"#,
    );
    let theme = Theme::load_ready(dir.source()).unwrap_or_else(|e| panic!("{e}"));
    let told = |id: &str, saved: f64| {
        let saved = BTreeMap::from([(id.to_string(), OptionValue::Number(saved))]);
        match theme::complete_options(&theme.def.options, &saved)[id] {
            OptionValue::Number(n) => n,
            _ => panic!("{id} is no number"),
        }
    };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
    for (id, saved, want) in [
        // As it always was.
        ("plain", 0.43, 0.45),
        ("plain", 0.42, 0.4),
        ("plain", 7.0, 1.0),
        ("any", 0.4321, 0.4321),
        // Between the steps, and past the ends.
        ("fine", 0.43, 0.43),
        ("fine", 0.4321, 0.43),
        ("fine", -3.0, 0.0),
        // A step of the slider that isn't one of `fine`, and the other way.
        ("odd", 0.05, 0.05),
        ("odd", 0.33, 0.33),
        // Not to be used.
        ("zero", 0.43, 0.45),
        ("negative", 0.43, 0.45),
        ("large", 0.43, 0.45),
        ("word", 0.43, 0.45),
        ("stepless", 0.4321, 0.4321),
    ] {
        let n = told(id, saved);
        assert!(near(n, want), "{id}: {saved} is told as {n}, not {want}");
        assert_eq!(told(id, n), n, "{id}: {saved} moves at the next start");
    }
    let noted: Vec<String> = theme.notes.list.iter().map(|n| n.to_string()).collect();
    assert_eq!(noted.len(), 5, "{noted:#?}");
    assert!(noted.iter().all(|n| n.contains("fine")), "{noted:#?}");
}

// ---- The modules, byte by byte -------------------------------------------------

const I32: u8 = 0x7f;
const F64: u8 = 0x7c;
const END: u8 = 0x0b;

fn leb(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

fn counted(bytes: &[u8]) -> Vec<u8> {
    [&leb(bytes.len()), bytes].concat()
}

fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    [leb(items.len()), items.concat()].concat()
}

fn module(sections: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    for (id, body) in sections {
        out.push(*id);
        out.extend(counted(body));
    }
    out
}

fn import(module: &str, name: &str, ty: u8) -> Vec<u8> {
    [
        counted(module.as_bytes()),
        counted(name.as_bytes()),
        vec![0, ty],
    ]
    .concat()
}

/// A module whose `bump` gives 1, importing `import` (a function of no
/// arguments) if given.
fn bump_module(imported: Option<(&str, &str)>) -> Vec<u8> {
    let mut sections = vec![(1, vector(&[vec![0x60, 0, 1, I32], vec![0x60, 0, 0]]))];
    let base = match imported {
        Some((m, n)) => {
            sections.push((2, vector(&[import(m, n, 1)])));
            1
        }
        None => 0,
    };
    sections.extend([
        (3, vector(&[vec![0]])),
        (7, vector(&[[counted(b"bump"), vec![0, base]].concat()])),
        (10, vector(&[counted(&[0, 0x41, 1, END])])),
    ]);
    module(&sections)
}

/// A module whose `export` counts its calls in its memory and gives the
/// count, but traps at the second; a theme that is its module alone, if
/// `own`.
fn counting_module(export: &str, own: bool) -> Vec<u8> {
    // i32.const 0, i32.load.
    const COUNT: [u8; 5] = [0x41, 0, 0x28, 2, 0];
    let code = [
        // No locals; count + 1, stored.
        &[0, 0x41, 0][..],
        &COUNT,
        &[0x41, 1, 0x6a, 0x36, 2, 0],
        // If it is 2, unreachable.
        &COUNT,
        &[0x41, 2, 0x46, 0x04, 0x40, 0x00, END],
        // The count, as an f64.
        &COUNT,
        &[0xb7, END],
    ]
    .concat();
    let mut sections = vec![
        (1, vector(&[vec![0x60, 0, 1, F64]])),
        (3, vector(&[vec![0]])),
        (5, vector(&[vec![0, 1]])),
        (
            7,
            vector(&[[counted(export.as_bytes()), vec![0, 0]].concat()]),
        ),
        (10, vector(&[counted(&code)])),
    ];
    if own {
        sections.push(theme_section("Counts"));
    }
    module(&sections)
}

/// An encoded string or table key: its length, then its bytes.
fn text(s: &str) -> Vec<u8> {
    [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat()
}

/// An encoded value, after its length.
fn framed(value: &[u8]) -> Vec<u8> {
    [&(value.len() as u32).to_le_bytes()[..], value].concat()
}

/// The section a theme that is its module alone carries its table in:
/// `{ api = 1, name = name }`.
fn theme_section(name: &str) -> (u8, Vec<u8>) {
    let table = [
        &[TABLE, 2, 0, 0, 0][..],
        &text("api"),
        &[NUMBER],
        &1f64.to_le_bytes(),
        &text("name"),
        &[STRING],
        &text(name),
    ]
    .concat();
    (0, [counted(b"gmnb.theme"), framed(&table)].concat())
}

/// A theme that is its module alone, `{ api = 1, name = name }`: its
/// `style` gives `{ keys = { gap = width / 10 + ctx_number(8) } }`, and its background
/// draws a white rectangle `width` wide through the import `rect`
/// (`("gmnb", "rect")`, what the host offers; another, what it refuses).
fn theme_module(name: &str, width: f32, rect: (&str, &str)) -> Vec<u8> {
    let number = |x: f64| [&[0x44][..], &x.to_le_bytes()].concat();
    // The style's frame, at 16 in its memory.
    let style = [
        &[TABLE, 1, 0, 0, 0][..],
        &text("keys"),
        &[TABLE, 1, 0, 0, 0],
        &text("gap"),
        &[NUMBER],
        &0f64.to_le_bytes(),
    ]
    .concat();
    // Store width / 10 + ctx_number(8) in the last eight bytes of the
    // frame (gap), then return the frame's address.
    let mut write = vec![0, 0x41, 16];
    write.extend(number(f64::from(width) / 10.0));
    write.extend([0x41, 8, 0x10, 2, 0xa0, 0x39, 0]);
    write.extend(leb(framed(&style).len() - 8));
    write.extend([0x41, 16, END]);
    // draw_background: paint_color(1, 1, 1, 1), then rect(0, 0, width, 1,
    // that paint); gives NaN (nil).
    let mut draw = vec![1, 1, I32];
    draw.extend(number(1.0).repeat(4));
    draw.extend([0x10, 0, 0x21, 0]);
    draw.extend(
        [
            number(0.0),
            number(0.0),
            number(f64::from(width)),
            number(1.0),
        ]
        .concat(),
    );
    draw.extend([0x20, 0, 0x10, 1]);
    draw.extend(number(f64::NAN));
    draw.push(END);
    module(&[
        (
            1,
            vector(&[
                vec![0x60, 4, F64, F64, F64, F64, 1, I32],
                vec![0x60, 5, F64, F64, F64, F64, I32, 0],
                vec![0x60, 0, 1, F64],
                vec![0x60, 0, 1, I32],
                vec![0x60, 1, I32, 1, F64],
            ]),
        ),
        (
            2,
            vector(&[
                import("gmnb", "paint_color", 0),
                import(rect.0, rect.1, 1),
                import("gmnb", "ctx_number", 4),
            ]),
        ),
        (3, vector(&[vec![2], vec![3]])),
        (5, vector(&[vec![0, 1]])),
        (
            7,
            vector(&[
                [counted(b"memory"), vec![2, 0]].concat(),
                [counted(b"draw_background"), vec![0, 3]].concat(),
                [counted(b"style"), vec![0, 4]].concat(),
            ]),
        ),
        (10, vector(&[counted(&draw), counted(&write)])),
        (
            11,
            vector(&[[vec![0, 0x41, 16, END], counted(&framed(&style))].concat()]),
        ),
        theme_section(name),
    ])
}
