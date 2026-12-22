//! The shipped themes' smoke test (docs/directions.md §12.13): the
//! built-in themes, and the two GMNB came with before (`BuiltIn::retired`),
//! from GMNB's own copies, each load with their modules compiled, give a
//! style light and dark, opaque and see-through, and draw a frame of each of
//! their layers, with no note, no error and nothing printed.
//!
//! What a theme draws is not checked here, only that it draws: the
//! thorough checks of each theme are kept outside the repository (AGENTS.md
//! says where).

use gmnb_theme::events::KeyKind;
use gmnb_theme::layer::{
    DisplayValue, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind, Role,
};
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Op, css};

/// A keypad of 4 rows of 4, the equals key last.
fn cells() -> Vec<KeyCell> {
    (0..16)
        .map(|i| {
            let (row, col) = (i / 4, i % 4);
            KeyCell {
                id: Some(i as u32),
                kind: match (row, col) {
                    (3, 3) => KeyKind::Equals,
                    (_, 3) => KeyKind::Operator,
                    (0, _) => KeyKind::Func,
                    _ => KeyKind::Number,
                },
                rect: [col as f32 * 90.0, row as f32 * 60.0, 85.0, 55.0],
                row,
                col,
                radius: 6.0,
                enabled: true,
                hovered: i == 5,
                pressed: false,
                checked: false,
            }
        })
        .collect()
}

/// Three digits at the end of a readout 360 wide.
fn glyphs() -> Glyphs {
    Glyphs {
        glyphs: (0..3)
            .map(|i| GlyphBox {
                x: 300.0 + i as f32 * 18.0,
                y: 40.0,
                w: 16.0,
                h: 40.0,
            })
            .collect(),
        size: 40.0,
        rect: [300.0, 40.0, 54.0, 40.0],
    }
}

fn shipped(id: &str) -> Theme {
    let theme =
        Theme::load_ready(Source::built_in(id).unwrap()).unwrap_or_else(|e| panic!("{id}: {e}"));
    assert!(theme.notes.is_empty(), "{id}: {:#?}", theme.notes);
    assert!(theme.modules_ready(), "{id}");
    theme
}

/// Each layer `id` has is drawn once, light and dark, opaque and
/// see-through, at its options' defaults; and its style is worked out first.
fn smoke(id: &str, name: &str, layers: &[LayerKind]) {
    let mut theme = shipped(id);
    assert_eq!(theme.def.meta.name, name);
    let has: Vec<LayerKind> = LayerKind::ALL
        .into_iter()
        .filter(|k| theme.draws(*k))
        .collect();
    assert_eq!(has, layers, "{id}'s layers");
    let cells = cells();
    let glyphs = glyphs();
    for (dark, opacity) in [(false, 1.0), (true, 1.0), (false, 0.1), (true, 0.1)] {
        let ctx = Ctx {
            dark,
            opacity,
            options: theme::complete_options(&theme.def.options, &Default::default()),
            ..Ctx::default()
        };
        let resolved = theme
            .style(&ctx)
            .unwrap_or_else(|e| panic!("{id} dark={dark}: {e}"));
        assert!(
            resolved.notes.is_empty(),
            "{id} dark={dark}: {:#?}",
            resolved.notes
        );
        for &kind in layers {
            let mut frame = Frame::sized(360.0, 600.0);
            frame.time = 1.5;
            frame.dt = 1.0 / 60.0;
            frame.pointer = Some((120.0, 90.0));
            frame.keys = Some(Keys {
                pad: 1,
                layout: 1,
                cells: &cells,
            });
            frame.value = Some(DisplayValue {
                readout: 1,
                version: 1,
                text: "123",
                glyphs: &glyphs,
                band: [0.0, 36.0, 360.0, 48.0],
                error: false,
                align_end: true,
                role: Role::Calculator,
                change: None,
                previous: None,
            });
            match theme.draw(kind, &ctx, &frame) {
                // (A layer may rest, drawing nothing, while nothing
                // happens: the background never does, but for Glaze's in an
                // opaque window, where the window's own colour is the wall.)
                Ok(drawn) => assert!(
                    kind != LayerKind::Background
                        || !drawn.list.ops.is_empty()
                        || (id == "glaze" && opacity == 1.0),
                    "{id}'s background dark={dark} drew nothing"
                ),
                Err(Failure::Failed(e)) => panic!("{id} {} dark={dark}: {e}", kind.name()),
                Err(Failure::Off) => panic!("{id} {} dark={dark}: off", kind.name()),
            }
            let notes = theme.take_draw_notes();
            assert!(
                notes.is_empty(),
                "{id} {} dark={dark}: {notes:#?}",
                kind.name()
            );
        }
    }
    assert!(theme.dead().is_none(), "{id}: {:?}", theme.dead());
    let log = theme.take_log();
    assert!(log.is_empty(), "{id} printed {log:#?}");
}

#[test]
fn aurora_loads_styles_and_draws() {
    use LayerKind::*;
    smoke("aurora", "Aurora", &[Background, Keypad, Display]);
}

#[test]
fn dapple_loads_styles_and_draws() {
    use LayerKind::*;
    smoke("dapple", "Dapple", &[Background]);
}

#[test]
fn glaze_loads_styles_and_draws() {
    use LayerKind::*;
    smoke("glaze", "Glaze", &[Background, Keypad, Display]);
}

#[test]
fn swirls_loads_styles_and_draws() {
    use LayerKind::*;
    smoke("swirls", "Swirls", &[Background, Keypad, Display]);
}

#[test]
fn sprinkles_loads_styles_and_draws() {
    use LayerKind::*;
    smoke(
        "sprinkles",
        "Sprinkles",
        &[Background, Keypad, Display, Overlay],
    );
}

/// The pictures layer `kind` of `theme` draws in a frame of this size with
/// "123" in its readout: where each lies, and whether it shows anything (a
/// module's that was never taken doesn't, and is no error).
fn pictures(theme: &mut Theme, kind: LayerKind, w: f32, h: f32) -> Vec<([f32; 4], bool)> {
    let ctx = Ctx {
        options: theme::complete_options(&theme.def.options, &Default::default()),
        ..Ctx::default()
    };
    theme.style(&ctx).unwrap();
    let glyphs = glyphs();
    let mut frame = Frame::sized(w, h);
    frame.value = Some(DisplayValue {
        readout: 1,
        version: 1,
        text: "123",
        glyphs: &glyphs,
        band: [0.0, 36.0, w, 48.0],
        error: false,
        align_end: true,
        role: Role::Calculator,
        change: None,
        previous: None,
    });
    let Ok(drawn) = theme.draw(kind, &ctx, &frame) else {
        panic!("{} at {w} by {h}", kind.name());
    };
    drawn
        .list
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Image { rect, canvas, .. } => {
                let shows = canvas
                    .as_ref()
                    .is_some_and(|c| c.pixels.iter().any(|b| *b > 0));
                Some((*rect, shows))
            }
            _ => None,
        })
        .collect()
}

/// Glaze's lip under the readout is there however wide the window is: its
/// module refused a picture wider than 2048, so a maximised window had none.
#[test]
fn glaze_has_its_lip_in_a_wide_window() {
    for w in [348.0, 1588.0, 3828.0] {
        let lip = pictures(&mut shipped("glaze"), LayerKind::Display, w, 118.0);
        assert!(
            !lip.is_empty() && lip.iter().all(|(rect, shows)| *shows && rect[2] >= w),
            "{w} wide: {lip:?}"
        );
    }
}

/// Dapple's shade reaches a window's last pixels, right and below: its
/// picture was rounded down, and left a bright line there.
#[test]
fn dapple_shades_a_window_to_its_edges() {
    let mut dapple = shipped("dapple");
    for (w, h) in [(420.0, 640.0), (421.0, 641.0), (1923.0, 1081.0)] {
        let shade = pictures(&mut dapple, LayerKind::Background, w, h);
        assert!(
            shade.iter().any(|([x, y, pw, ph], shows)| {
                *shows && *x <= 0.0 && *y <= 0.0 && x + pw >= w && y + ph >= h
            }),
            "{w} by {h}: {shade:?}"
        );
    }
}

/// A set bit and the calendar's chosen day keep what they are chosen by
/// under the pointer and pressed: their text is in the colour that reads
/// on it, and Aurora's was left on the page's own.
#[test]
fn what_is_chosen_stays_so_under_the_pointer() {
    for id in ["aurora", "dapple", "glaze"] {
        let mut theme = shipped(id);
        for dark in [false, true] {
            let ctx = Ctx {
                dark,
                options: theme::complete_options(&theme.def.options, &Default::default()),
                ..Ctx::default()
            };
            let css = css::properties(&theme.style(&ctx).unwrap().style);
            for path in ["programmer.bit", "date.calendar.day"] {
                let of = |state: &str| {
                    ["background-color", "background-image"]
                        .map(|p| css[&css::property(&format!("{path}.{state}"), p)].clone())
                };
                let [color, image] = of("checked");
                for state in ["checked-hover", "checked-active"] {
                    let [c, i] = of(state);
                    assert!(
                        c == color && (image == "none" || i.ends_with(&image)),
                        "{id}'s {path} {state} dark={dark}: {c} {i}, not {color} {image}"
                    );
                }
            }
        }
    }
}
