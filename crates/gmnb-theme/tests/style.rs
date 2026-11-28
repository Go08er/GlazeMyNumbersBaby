//! The style pipeline without a toolkit: the base look, the built-in
//! themes in the real engine, discovery, and the names of options
//! (docs/theming.md, "Tests the engine must have": 3 and 7).

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use appcore::metrics;
use gmnb_theme::theme::{self, LoadError, Source, Theme};
use gmnb_theme::types::*;
use gmnb_theme::{Ctx, Engine, Limits, OptionValue, Style, ThemeValue, resolve};

fn ctx(dark: bool, opacity: f32) -> Ctx {
    Ctx {
        dark,
        opacity,
        ..Ctx::default()
    }
}

/// What a script's `return …` converts to, with the `gmnb` library there.
fn value(src: &str) -> ThemeValue {
    let engine = Engine::with_globals(Limits::default(), |lua| {
        gmnb_theme::library::register(lua, gmnb_theme::library::without_drawing)
    })
    .unwrap();
    engine.load("=style", src).unwrap()
}

/// A theme in a folder of its own, from its `theme.luau`.
fn theme_dir(name: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gmnb-theme-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), source).unwrap();
    dir
}

fn load(name: &str, source: &str) -> Result<Theme, LoadError> {
    let dir = theme_dir(name, source);
    let limits = Limits {
        load: Duration::from_millis(100),
        style: Duration::from_millis(50),
        ..Limits::default()
    };
    let theme = Theme::load(Source::folder(name, &dir), limits);
    let _ = std::fs::remove_dir_all(&dir);
    theme
}

// ---- 3: `{}` is the base ---------------------------------------------------

#[test]
fn an_empty_style_is_exactly_the_base() {
    for dark in [false, true] {
        for opacity in [1.0, 0.5, 0.1] {
            let c = ctx(dark, opacity);
            let r = resolve(&c, &value("return {}"));
            assert!(r.notes.is_empty(), "{:?}", r.notes);
            assert_eq!(r.style, Style::base(&c));
        }
    }
    let mut theme = load(
        "empty",
        "return { api = 1, name = 'Empty', style = function() return {} end }",
    )
    .unwrap();
    let c = ctx(true, 1.0);
    assert_eq!(theme.style(&c).unwrap().style, Style::base(&c));
    // And so is a theme with no `style` at all.
    let mut theme = load("none", "return { api = 1, name = 'None' }").unwrap();
    assert_eq!(theme.style(&c).unwrap().style, Style::base(&c));
}

/// The resolved base is DGMNB's: pinned against the constants DGMNB draws
/// with, not against copies of them.
#[test]
fn the_base_is_dgmnbs() {
    for dark in [false, true] {
        let c = ctx(dark, 1.0);
        let s = Style::base(&c);
        let p = appcore::palette::Palette::new(dark, None);
        assert_eq!(s.fill("window.background"), Fill::color(p.bg));
        assert_eq!(s.color("window.color"), p.fg);
        assert_eq!(s.number("keys.gap"), metrics::calc::KEY_GAP);
        assert_eq!(s.number("keys.gap_compact"), metrics::calc::KEY_GAP_COMPACT);
        assert_eq!(s.radius("keys.radius"), Radius::all(metrics::shape::RADIUS));
        let number = s.control("keys.number").unwrap();
        assert_eq!(number.background, Fill::color(p.surface));
        assert_eq!(number.color, p.fg);
        assert_eq!(
            number.font.size,
            metrics::text::KEY.size + metrics::text::NUMBER_KEY_SIZE_ADD
        );
        assert_eq!(number.font.weight, metrics::text::NUMBER_KEY_WEIGHT);
        assert_eq!(number.font.family[0], INTER);
        assert_eq!(number.radius, Radius::all(metrics::shape::RADIUS));
        let func = s.control("keys.func").unwrap();
        assert_eq!(
            (func.background.clone(), func.color),
            (Fill::color(p.surface2), p.fg)
        );
        assert_eq!(func.font.size, metrics::text::KEY.size);
        assert_eq!(func.font.weight, metrics::text::KEY.weight);
        let op = s.control("keys.operator").unwrap();
        assert_eq!(
            (op.background.clone(), op.color),
            (Fill::color(p.surface2), p.accent_text)
        );
        let eq = s.control("keys.equals").unwrap();
        assert_eq!(
            (eq.background.clone(), eq.color),
            (Fill::color(p.accent), p.on_accent)
        );
        // Hover and press are overlays, a disabled key fades its glyph, and
        // a toggle that is on is the accent's.
        assert_eq!(func.hover, State::overlay(p.hover));
        assert_eq!(func.active, State::overlay(p.press));
        assert_eq!(func.disabled.fade, Some(metrics::controls::DISABLED_ALPHA));
        assert_eq!(func.checked, State::filled(p.accent, p.on_accent));
        assert_eq!(
            s.icon("keys.icon").unwrap().size,
            metrics::controls::KEY_ICON
        );
        let tab = s.control("panel.tabs.item").unwrap();
        assert_eq!(tab.min_height, metrics::panel::TAB_H);
        assert_eq!(tab.background, Fill::none());
        assert_eq!(tab.checked, State::filled(p.accent, p.on_accent));
        assert_eq!(
            (tab.font.size, tab.font.weight),
            (metrics::text::STRONG.size, metrics::text::STRONG.weight)
        );
        assert!(s.flag("panel.tabs.stretch"));
        assert_eq!(s.number("panel.tabs.gap"), 0.0);
        let seg = s.control("segmented.item").unwrap();
        assert_eq!(seg.min_height, metrics::controls::SEGMENTED_H);
        assert_eq!(
            seg.padding,
            Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X)
        );
        assert_eq!(tab.padding, seg.padding);
        assert_eq!(seg.background, Fill::color(p.surface2));
        assert_eq!(seg.font.size, metrics::text::SMALL.size);
        assert_eq!(s.number("segmented.gap"), metrics::controls::SEGMENTED_GAP);
        // Nothing is see-through at full opacity.
        assert!(s.shadows("window.text_halo").is_empty());
        assert_eq!(s.fill("plain.background").as_color().unwrap()[3], 0.0);
        assert_eq!(s.number("icons.stroke"), metrics::shape::ICON_STROKE);
        assert_eq!(s.number("layout.calculator.panel_width"), 292.0);
    }
    // See-through: a scrim under text and a halo around it.
    let c = ctx(true, 0.1);
    let s = Style::base(&c);
    let p = appcore::palette::Palette::new(true, None);
    assert_eq!(s.fill("plain.background"), Fill::color(p.text_scrim(0.1)));
    assert_eq!(s.fill("header.background"), Fill::color(p.text_scrim(0.1)));
    assert_eq!(s.fill("display.background"), Fill::color(p.text_scrim(0.1)));
    let halo = s.shadows("window.text_halo");
    assert_eq!(halo.len(), 2);
    assert_eq!((halo[0].blur, halo[0].color[3]), (3.0, 0.9));
    assert_eq!((halo[1].blur, halo[1].color[3]), (10.0, 0.75));
    assert_eq!(s.shadows("display.halo"), halo);
    // The keys stay opaque surfaces.
    assert_eq!(
        s.control("keys.number").unwrap().background,
        Fill::color(p.surface)
    );
}

// ---- 4: unknown keys and wrong types ---------------------------------------------

// ---- 5: the limits of loading and `style` -------------------------------------

// ---- 7: the built-in themes -------------------------------------------------------

const PALETTES: [&str; 7] = [
    "aurora", "ember", "abyss", "orchard", "graphite", "system", "custom",
];

fn built_in(id: &str) -> Theme {
    let theme = Theme::load_ready(Source::built_in(id).unwrap(), common::limits())
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    assert!(theme.notes.is_empty(), "{id}: {:#?}", theme.notes);
    theme
}

/// Aurora and a small theme of its own load in the real engine, their `style` runs for every
/// combination of options that matters, and every key they return is one
/// the schema knows, of the right type: no notes at all.
#[test]
fn the_built_in_themes_load_and_return_only_known_keys() {
    let mut aurora = built_in("aurora");
    assert_eq!(aurora.def.meta.name, "Aurora");
    assert_eq!(aurora.def.fonts, ["fonts/Outfit-Variable.ttf"]);
    assert_eq!(aurora.credits()[0].0, "Outfit typeface");
    assert!(aurora.credits()[0].1.contains("SIL OPEN FONT LICENSE"));
    assert_eq!(aurora.font_files().len(), 1);
    let ids: Vec<&str> = aurora.def.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "palette",
            "system_note",
            "primary",
            "secondary",
            "living",
            "motion_note"
        ]
    );
    for name in ["background", "keypad", "display"] {
        assert!(aurora.def.layers[name].draw.is_some(), "{name}");
    }
    assert!(aurora.def.layers["keypad"].place.is_some());
    assert!(aurora.def.layers["keypad"].pointer);
    for palette in PALETTES {
        for dark in [false, true] {
            for opacity in [1.0, 0.5, 0.1] {
                for accent in [None, Some([0.2, 0.8, 0.4])] {
                    let saved = BTreeMap::from([(
                        "palette".to_string(),
                        OptionValue::Text(palette.to_string()),
                    )]);
                    let c = Ctx {
                        dark,
                        accent,
                        opacity,
                        options: theme::complete_options(&aurora.def.options, &saved),
                        ..Ctx::default()
                    };
                    let r = aurora
                        .style(&c)
                        .unwrap_or_else(|e| panic!("{palette} {dark} {opacity}: {e}"));
                    assert!(
                        r.notes.is_empty(),
                        "{palette} {dark} {opacity}: {:#?}",
                        r.notes
                    );
                    let s = &r.style;
                    assert_eq!(s.radius("keys.radius"), Radius::all(14.0));
                    assert_eq!(s.number("keys.gap"), 5.0);
                    assert!(!s.flag("panel.tabs.stretch"));
                    assert!(s.native().contains(&"segmented"));
                    let eq = s.control("keys.equals").unwrap();
                    assert!(matches!(eq.background.0.first(), Some(Paint::Gradient(_))));
                    assert_eq!(eq.font.family, ["Outfit"]);
                    assert_eq!(eq.hover.brightness, Some(1.12));
                    assert_eq!(eq.hover.overlay, None);
                }
            }
        }
    }
    assert!(aurora.take_log().is_empty());
    // The options' own functions.
    let c = |palette: &str| Ctx {
        options: theme::complete_options(
            &aurora.def.options,
            &BTreeMap::from([("palette".to_string(), OptionValue::Text(palette.into()))]),
        ),
        ..Ctx::default()
    };
    let option = |id: &str| aurora.def.options.iter().find(|o| o.id == id).unwrap();
    assert!(!aurora.visible(option("primary"), &c("aurora")));
    assert!(aurora.visible(option("primary"), &c("custom")));
    assert!(aurora.visible(option("system_note"), &c("system")));
    assert!(aurora.visible(option("living"), &c("aurora")));
    let action = &option("secondary").actions[0];
    assert_eq!(action.label, "Complement");
    let changed = aurora.run_action(action, &c("custom")).unwrap();
    assert_eq!(
        changed,
        BTreeMap::from([("secondary".to_string(), OptionValue::Text("#d0ff4d".into()))])
    );

    // A small theme of its own (the one in docs/theming.md's "A theme in
    // twenty lines"): tokens only, an accent option, a toggle.
    let mut typewriter = load(
        "typewriter",
        r##"return {
	api = 1,
	name = "Typewriter",
	options = {
		{ id = "accent", type = "color", label = "Accent", default = "#e5484d" },
		{ id = "square", type = "toggle", label = "Square corners", default = true },
	},
	style = function(ctx)
		local corner = if ctx.options.square then 2 else 8
		return {
			colors = gmnb.base(ctx.dark, ctx.options.accent),
			fonts = { ui = "monospace", display = "monospace" },
			shape = { radius = corner, row_radius = corner, card_radius = corner * 2 },
			keys = { gap = 2 },
		}
	end,
}"##,
    )
    .unwrap();
    assert_eq!(typewriter.def.meta.name, "Typewriter");
    for dark in [false, true] {
        for opacity in [1.0, 0.5, 0.1] {
            for square in [true, false] {
                let saved = BTreeMap::from([("square".to_string(), OptionValue::Bool(square))]);
                let c = Ctx {
                    dark,
                    opacity,
                    options: theme::complete_options(&typewriter.def.options, &saved),
                    ..Ctx::default()
                };
                let r = typewriter.style(&c).unwrap();
                assert!(r.notes.is_empty(), "{:#?}", r.notes);
                let s = &r.style;
                let corner = if square { 2.0 } else { 8.0 };
                assert_eq!(s.radius("keys.radius"), Radius::all(corner));
                assert_eq!(s.number("keys.gap"), 2.0);
                assert_eq!(s.control("keys.number").unwrap().font.family, ["monospace"]);
                // The accent is the option's, worked out as the base's is.
                let p = appcore::palette::Palette::new(dark, Some(appcore::color::hex(0xe5484d)));
                assert_eq!(s.tokens.colors.accent, p.accent);
                assert_eq!(
                    s.control("keys.equals").unwrap().background,
                    Fill::color(p.accent)
                );
            }
        }
    }
}

/// Every page fits the least window, 300 × 400 (docs/theming.md, open
/// point 2), under Aurora too. Its keys asked for 40 × 38 at least and its
/// bits for 14 × 30, where the base's ask for nothing: there the window
/// grew instead (Standard to 300 × 470, Scientific to 300 × 581). Now the
/// keys and the bits take what room the window gives them, as the base's.
#[test]
fn auroras_keys_keep_no_least_size_beyond_the_bases() {
    let mut aurora = built_in("aurora");
    let base = Style::base(&Ctx::default());
    for palette in PALETTES {
        for dark in [false, true] {
            for opacity in [1.0, 0.5] {
                let saved = BTreeMap::from([(
                    "palette".to_string(),
                    OptionValue::Text(palette.to_string()),
                )]);
                let c = Ctx {
                    dark,
                    opacity,
                    options: theme::complete_options(&aurora.def.options, &saved),
                    ..Ctx::default()
                };
                let style = aurora.style(&c).unwrap().style.clone();
                for path in ["keys.min_width", "keys.min_height"] {
                    assert!(
                        style.number(path) <= base.number(path),
                        "{palette} {dark} {opacity} {path}: {} (the base's: {})",
                        style.number(path),
                        base.number(path)
                    );
                }
                for path in [
                    "keys.number",
                    "keys.func",
                    "keys.operator",
                    "keys.equals",
                    "programmer.bit",
                ] {
                    let (ours, theirs) =
                        (style.control(path).unwrap(), base.control(path).unwrap());
                    assert!(
                        ours.min_width <= theirs.min_width && ours.min_height <= theirs.min_height,
                        "{palette} {dark} {opacity} {path}: {} × {} (the base's: {} × {})",
                        ours.min_width,
                        ours.min_height,
                        theirs.min_width,
                        theirs.min_height
                    );
                }
            }
        }
    }
}

/// The themes Settings lists after the base look: every theme folder, the
/// built-in themes' ids first in their order (where there is a folder, or
/// GMNB's own copy stands in for one that couldn't be written), then the
/// rest by id, then `GMNB_THEME_DIR`'s. A folder with a built-in theme's
/// id is that theme, whoever wrote it.
#[test]
fn discovery_lists_built_ins_then_the_rest() {
    let root = std::env::temp_dir().join(format!("gmnb-themes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |id: &str, text: &str| {
        std::fs::create_dir_all(root.join(id)).unwrap();
        std::fs::write(root.join(id).join("theme.luau"), text).unwrap();
    };
    write(
        "zebra",
        "return { api = 1, name = 'Zebra', description = 'Stripes.' }",
    );
    write("aurora", "return { api = 1, name = 'My Aurora' }");
    write("swirls", "return { api = 1, name = 'My Swirls' }");
    write("broken", "return {");
    write("aardvark", "return { api = 1, name = 'Aardvark' }");
    write("Bad Name", "return { api = 1, name = 'x' }");
    write("base", "return { api = 1, name = 'x' }");
    write(".gmnb-new-aurora-1-2-3", "return { api = 1, name = 'x' }");
    std::fs::create_dir_all(root.join("empty")).unwrap();
    let dev = root.join("zebra");
    // Sprinkles' folder couldn't be written this run; Aurora's is the user's.
    let embedded = ["sprinkles".to_string()];
    let sources = theme::discover(Some(&root), &embedded, Some(&dev));
    let ids: Vec<(&str, theme::Origin)> =
        sources.iter().map(|s| (s.id.as_str(), s.origin)).collect();
    use theme::Origin::*;
    assert_eq!(
        ids,
        [
            ("aurora", Folder),
            ("sprinkles", BuiltIn),
            ("swirls", Folder),
            ("aardvark", Folder),
            ("broken", Folder),
            ("zebra", Folder),
            ("dev", Dev)
        ]
    );
    assert_eq!(sources[1].dir(), None);
    assert_eq!(sources[2].dir(), Some(root.join("swirls").as_path()));
    let listed = theme::list(&sources, &common::limits());
    assert_eq!(listed[0].meta.as_ref().unwrap().name, "My Aurora");
    assert_eq!(listed[1].meta.as_ref().unwrap().name, "Sprinkles");
    assert_eq!(listed[2].meta.as_ref().unwrap().name, "My Swirls");
    assert_eq!(listed[3].meta.as_ref().unwrap().name, "Aardvark");
    assert!(
        listed[4]
            .meta
            .as_ref()
            .unwrap_err()
            .contains("syntax error")
    );
    assert_eq!(
        listed[5].meta.as_ref().unwrap().description.as_deref(),
        Some("Stripes.")
    );
    assert_eq!(listed[6].meta.as_ref().unwrap().name, "Zebra");
    // No themes folder: only what GMNB's own copies stand in for.
    assert!(theme::discover(None, &[], None).is_empty());
    let all: Vec<String> = theme::BUILT_IN.iter().map(|b| b.id.to_string()).collect();
    let ids: Vec<String> = theme::discover(None, &all, None)
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, ["aurora", "sprinkles", "swirls"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// H-a11y-1: every option and every choice is named for a screen reader
/// and the keyboard user: one with no label, or a blank one, is named by
/// its id (Settings builds its row, switch, slider or tile from the label).
#[test]
fn every_option_and_choice_has_a_name() {
    let theme = load(
        "names",
        r#"return {
            name = "Names", api = 1,
            options = {
                { id = "s", type = "slider" },
                { id = "t", type = "toggle", label = "" },
                { id = "c", type = "choice", label = "Pick",
                  choices = { { id = "a", label = "" }, { id = "b" } } },
                { id = "n", type = "note" },
            },
            style = function(ctx) return {} end,
        }"#,
    )
    .unwrap();
    for o in &theme.def.options {
        if matches!(o.kind, theme::OptionKind::Note) {
            continue;
        }
        assert!(!o.label.trim().is_empty(), "option {} has no name", o.id);
        if let theme::OptionKind::Choice { choices, .. } = &o.kind {
            for c in choices {
                assert!(!c.label.trim().is_empty(), "choice {} has no name", c.id);
            }
        }
    }
}
