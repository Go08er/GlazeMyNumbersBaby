//! The template theme (`modules/template`, built by `modules/build.sh` into
//! `tests/themes/template/theme.wasm`; docs/theming-wasm.md walks through
//! it): a theme that is its `theme.wasm` alone loads with no notes, has its
//! table's name and option and its four hooks, and gives what its Luau twin
//! (below, written as a Luau theme would write it) gives: the same style
//! value for every mode and accent, and the same frames of each layer, op
//! for op. So the SDK's wrappers it calls (`colors::base`, `hex`, `mix`,
//! `alpha`, gradients, `rect`, `circle`, `rounded_rect`, `border`, `stroke`
//! of a path, `glyph`, the frame's, keys' and readout's readers, the
//! encoder) are held to Luau's calls too.
use std::collections::BTreeMap;
use std::path::PathBuf;

use gmnb_theme::events::{Event, EventKind, KeyKind, Page};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind, Role,
};
use gmnb_theme::theme::{OptionKind, Source, Theme};
use gmnb_theme::tokens::OptionValue;
use gmnb_theme::{Ctx, Limits};

const TWIN: &str = r##"
local PRESS = 0.4
local function accent(ctx) return gmnb.hex(ctx.options.accent or "#e5484d") end
local function palette(ctx) return gmnb.base(ctx.dark, accent(ctx)) end
return {
	api = 1,
	name = "Template",
	description = "A starting point: one accent of your choosing, a dusk sky, keys that answer.",
	author = "GMNB contributors",
	license = "MIT",
	options = { { id = "accent", type = "color", label = "Accent", default = "#e5484d" } },
	style = function(ctx)
		local corner = 8
		return {
			colors = palette(ctx),
			shape = { radius = corner, row_radius = corner, card_radius = corner * 2 },
			keys = { gap = 2 },
		}
	end,
	layers = {
		background = { draw = function(draw, frame)
			local c = palette(frame.ctx)
			draw:rect(0, 0, frame.width, frame.height,
				gmnb.linear({ angle = 180, colors = { c.bg, gmnb.mix(c.bg, accent(frame.ctx), 0.2) } }))
			draw:circle((frame.time * 12) % frame.width, 40, 1.5, gmnb.white)
			return 1 / 15
		end },
		keypad = { pointer = true, events = { press = PRESS }, draw = function(draw, frame)
			local a = accent(frame.ctx)
			for _, key in frame.keys do
				local r = key.rect
				if key.pressed then
					draw:rounded_rect(r.x, r.y, r.w, r.h, key.radius, gmnb.alpha(a, 0.35))
				elseif key.hovered then
					draw:border(r.x, r.y, r.w, r.h, key.radius, 2, a)
				end
			end
			local again = nil
			for _, e in frame.events do
				if e.kind == "press" then
					local t = e.age / PRESS
					draw:stroke(gmnb.path():circle(e.x, e.y, 6 + 30 * t), 2, gmnb.alpha(a, 1 - t))
					again = 0
				end
			end
			return again
		end },
		display = { draw = function(draw, frame)
			local v = frame.value
			if not v then return nil end
			local c = palette(frame.ctx)
			local ink = if v.error then c.danger else c.fg
			for _, g in v.glyphs do draw:glyph(g, ink) end
			draw:rounded_rect(v.rect.x, v.rect.y + v.rect.h + 2, v.rect.w, 2, 1, accent(frame.ctx))
			return nil
		end },
	},
}
"##;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn template() -> Theme {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/themes/template");
    Theme::load_ready(Source::folder("template", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"))
}

fn twin() -> (Dir, Theme) {
    // A folder of its own for each call: the tests run at once.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("gmnb-template-twin-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), TWIN).unwrap();
    let t = Theme::load_ready(Source::folder("template", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(t.notes.is_empty(), "{:?}", t.notes);
    (Dir(dir), t)
}

fn contexts() -> Vec<Ctx> {
    let mut out = Vec::new();
    for dark in [false, true] {
        for accent in [
            None,
            Some("#e5484d"),
            Some("#3366ff"),
            Some("#ffffff"),
            Some("#000000"),
        ] {
            for desktop in [None, Some([0.2, 0.7, 0.4])] {
                let mut options = BTreeMap::new();
                if let Some(a) = accent {
                    options.insert("accent".to_string(), OptionValue::Text(a.into()));
                }
                out.push(Ctx {
                    dark,
                    accent: desktop,
                    opacity: if dark { 0.6 } else { 1.0 },
                    options,
                    ..Ctx::default()
                });
            }
        }
    }
    out
}

#[test]
fn the_template_loads_alone_with_its_table_and_hooks() {
    let t = template();
    assert!(t.notes.is_empty(), "{:?}", t.notes);
    assert!(t.is_wasm_only());
    assert_eq!(t.def.meta.name, "Template");
    assert_eq!(t.def.options.len(), 1);
    let option = &t.def.options[0];
    assert_eq!(option.id, "accent");
    assert!(
        matches!(option.kind, OptionKind::Color),
        "{:?}",
        option.kind
    );
    let hooks: Vec<String> = t
        .def
        .layers
        .iter()
        .flat_map(|(name, l)| {
            [("draw", l.draw.is_some()), ("place", l.place.is_some())]
                .into_iter()
                .filter(|(_, has)| *has)
                .map(move |(hook, _)| format!("{name}.{hook}"))
        })
        .collect();
    assert_eq!(hooks, ["background.draw", "display.draw", "keypad.draw"]);
    // (Its `style` is the export: the next test calls it.)
    assert!(t.def.style.is_some());
    let keypad = t.layer(LayerKind::Keypad).expect("a keypad layer");
    assert!(keypad.pointer);
}

#[test]
fn the_templates_style_is_its_luau_twins() {
    let mut t = template();
    let (_d, mut luau) = twin();
    for ctx in contexts() {
        let (a, b) = (
            t.style_value(&ctx).unwrap(),
            luau.style_value(&ctx).unwrap(),
        );
        assert_eq!(a, b, "{ctx:?}");
        assert_eq!(t.style(&ctx).unwrap(), luau.style(&ctx).unwrap(), "{ctx:?}");
    }
    assert!(t.take_draw_notes().is_empty());
}

#[test]
fn the_templates_layers_draw_what_its_luau_twin_draws() {
    let t = template();
    let (_d, luau) = twin();
    let cells: Vec<KeyCell> = (0..6)
        .map(|i| KeyCell {
            id: Some(i),
            kind: KeyKind::Number,
            rect: [i as f32 * 52.0, 10.5, 48.0, 40.0],
            row: 0,
            col: i as i32,
            radius: 6.5,
            enabled: true,
            hovered: i == 2,
            pressed: i == 4,
            checked: false,
        })
        .collect();
    let mut press = Event::at(
        EventKind::Press,
        Page::Calculator,
        [200.0, 10.0, 48.0, 40.0],
    );
    press.x = 224.5;
    press.y = 30.0;
    press.key = Some((Some(4), KeyKind::Number));
    let glyphs = Glyphs {
        glyphs: (0..5)
            .map(|i| GlyphBox {
                x: 20.0 + 18.0 * i as f32,
                y: 8.0,
                w: 16.0,
                h: 30.0,
            })
            .collect(),
        size: 32.0,
        rect: [20.0, 8.0, 88.0, 30.0],
    };
    let mut drawn = 0;
    for ctx in contexts() {
        for (time, width) in [(0.0, 760.0), (3.25, 760.0), (100.0, 333.0)] {
            let frame = Frame {
                time,
                ..Frame::sized(width, 640.0)
            };
            let x = t.draw(LayerKind::Background, &ctx, &frame).unwrap();
            assert_eq!(x, luau.draw(LayerKind::Background, &ctx, &frame).unwrap());
            drawn += x.list.ops.len();
        }
        for (age, pointer) in [
            (None, None),
            (Some(0.1), Some((120.0, 30.0))),
            (Some(0.39), None),
        ] {
            let frame = Frame {
                pointer,
                events: age.map(|age| (age, &press)).into_iter().collect(),
                keys: Some(Keys {
                    pad: 1,
                    layout: 1,
                    cells: &cells,
                }),
                ..Frame::sized(320.0, 60.0)
            };
            let x = t.draw(LayerKind::Keypad, &ctx, &frame).unwrap();
            assert_eq!(x, luau.draw(LayerKind::Keypad, &ctx, &frame).unwrap());
            drawn += x.list.ops.len();
        }
        for (error, change) in [(false, None), (true, Some((ChangeKind::Error, 0.2, 1)))] {
            let frame = Frame {
                value: Some(DisplayValue {
                    readout: 1,
                    // (Another value, another version: Luau keeps a value's
                    // tables until it changes.)
                    version: 1 + u64::from(error),
                    text: "12345",
                    glyphs: &glyphs,
                    band: [0.0, 0.0, 300.0, 50.0],
                    error,
                    align_end: true,
                    role: Role::Calculator,
                    change,
                    previous: None,
                }),
                ..Frame::sized(300.0, 50.0)
            };
            let x = t.draw(LayerKind::Display, &ctx, &frame).unwrap();
            assert_eq!(
                x,
                luau.draw(LayerKind::Display, &ctx, &frame).unwrap(),
                "error {error}, {ctx:?}"
            );
            drawn += x.list.ops.len();
        }
    }
    assert!(drawn > 500, "{drawn}");
    for theme in [&t, &luau] {
        assert!(theme.take_draw_notes().is_empty());
    }
}
