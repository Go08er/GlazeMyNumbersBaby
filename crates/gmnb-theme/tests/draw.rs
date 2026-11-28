//! Aurora's layers without a toolkit, in the real engine (docs/theming.md,
//! "Drawing"): what each draws and asks for.

mod common;

use std::time::Instant;

use gmnb_theme::draw::{MaskMode, Op};
use gmnb_theme::events::{Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind,
    Role,
};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::types::*;
use gmnb_theme::{Ctx, Limits, OptionValue};

fn message(failure: Failure) -> String {
    match failure {
        Failure::Failed(e) => e.to_string(),
        Failure::Off => "off".into(),
    }
}

// ---- The frame ---------------------------------------------------------------------------------

fn cell(id: u32, row: i32, col: i32) -> KeyCell {
    KeyCell {
        id: Some(id),
        kind: KeyKind::Number,
        rect: [col as f32 * 50.0, row as f32 * 40.0, 46.0, 36.0],
        row,
        col,
        radius: 4.0,
        enabled: true,
        hovered: false,
        pressed: false,
        checked: false,
    }
}

fn glyphs(n: usize, x0: f32) -> Glyphs {
    Glyphs {
        glyphs: (0..n)
            .map(|i| GlyphBox {
                x: x0 + i as f32 * 20.0,
                y: 30.0,
                w: 18.0,
                h: 40.0,
            })
            .collect(),
        size: 52.0,
        rect: [x0, 30.0, n as f32 * 20.0, 40.0],
    }
}

// ---- Previews -------------------------------------------------------------------------------------

// ---- The built-in themes ----------------------------------------------------------------------------

fn built_in(id: &str, limits: Limits) -> Theme {
    Theme::load_ready(Source::built_in(id).unwrap(), limits).unwrap()
}

fn aurora_ctx(dark: bool, palette: &str, living: bool) -> Ctx {
    Ctx {
        dark,
        options: [
            ("palette".to_string(), OptionValue::Text(palette.into())),
            ("primary".to_string(), OptionValue::Text("#7c4dff".into())),
            ("secondary".to_string(), OptionValue::Text("#ff6fb5".into())),
            ("living".to_string(), OptionValue::Bool(living)),
        ]
        .into(),
        ..Ctx::default()
    }
}

/// A calculator keypad's cells, 6 rows of 4.
fn keypad_cells() -> Vec<KeyCell> {
    let mut cells = Vec::new();
    for row in 0..6 {
        for col in 0..4 {
            let mut c = cell((row * 4 + col) as u32, row, col);
            c.rect = [col as f32 * 90.0, row as f32 * 60.0, 85.0, 55.0];
            c.radius = 14.0;
            c.kind = match (row, col) {
                (5, 3) => KeyKind::Equals,
                (_, 3) => KeyKind::Operator,
                (0 | 1, _) => KeyKind::Func,
                _ => KeyKind::Number,
            };
            cells.push(c);
        }
    }
    cells
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// Aurora's three layers in the real engine, under the real limits: what
/// they draw at rest and mid-animation, and what they ask for. (The
/// limits are of processor time, so a shared machine
/// taking the processor away for a while fails nothing here.)
#[test]
fn auroras_layers_draw_within_their_limits() {
    let theme = built_in("aurora", common::limits());
    assert_eq!(
        theme
            .def
            .layers
            .iter()
            .flat_map(|(name, l)| {
                [("draw", l.draw.is_some()), ("place", l.place.is_some())]
                    .into_iter()
                    .filter(|(_, has)| *has)
                    .map(move |(hook, _)| format!("{name}.{hook}"))
            })
            .collect::<Vec<_>>(),
        [
            "background.draw",
            "display.draw",
            "keypad.draw",
            "keypad.place"
        ]
    );
    let notes = &theme.notes;
    assert!(notes.is_empty(), "{notes:?}");
    let ok = |r: Result<Drawn, Failure>| match r {
        Ok(d) => d,
        Err(e) => panic!("{}", message(e)),
    };

    // ---- Background.
    for (dark, palette) in [
        (true, "aurora"),
        (false, "ember"),
        (true, "system"),
        (false, "custom"),
    ] {
        let still = aurora_ctx(dark, palette, false);
        let f = Frame::sized(760.0, 640.0);
        let drawn = ok(theme.draw(LayerKind::Background, &still, &f));
        // Over the sky, which is the window's own background: its stars
        // in the dark (a window of this size has all 160), the aurora's
        // light as a mask (the picture its light module makes of a field,
        // over the top four fifths of the window), the lights that show
        // through it and the grain; and it stands.
        let stars = if dark { 160 } else { 0 };
        let ops = &drawn.list.ops;
        assert_eq!(ops.len(), stars + 6, "{palette}");
        assert_eq!(drawn.again, None);
        assert!(matches!(ops[stars], Op::PushMask(MaskMode::Alpha)));
        assert!(
            matches!(&ops[stars + 1], Op::Image { rect, canvas: Some(c), .. }
                if *rect == [0.0, 0.0, 760.0, 512.0] && c.premultiplied)
        );
        assert!(matches!(ops[stars + 2], Op::Pop));
        assert!(
            matches!(&ops[stars + 3], Op::Rect { rect, paint: Paint::Gradient(g) }
                if *rect == [0.0, 0.0, 760.0, 640.0] && g.colors.len() == 6)
        );
        assert!(
            matches!(&ops[stars + 5], Op::Tile { rect, canvas: Some(c), .. }
                if *rect == [0.0, 0.0, 760.0, 640.0] && (c.width, c.height) == (192, 192))
        );
        // Living: again in a fifteenth of a second.
        let living = aurora_ctx(dark, palette, true);
        let drawn = ok(theme.draw(LayerKind::Background, &living, &f));
        assert_eq!(drawn.again, Some(0.066));
        // Under reduced motion it is a still picture whatever it returns.
        let quiet = Frame {
            motion: false,
            ..f.clone()
        };
        assert_eq!(
            ok(theme.draw(LayerKind::Background, &living, &quiet))
                .list
                .ops
                .len(),
            stars + 6
        );
    }
    // (The dark Aurora from here on: 160 stars and six more.)
    let standing = 166;
    let living = aurora_ctx(true, "aurora", true);
    let mut press = Event::at(
        EventKind::Press,
        Page::Calculator,
        [10.0, 300.0, 85.0, 55.0],
    );
    press.source = Some(PressSource::Key);
    press.via = Some(Via::Pointer);
    press.key = Some((Some(14), KeyKind::Number));
    let result = Event::at(
        EventKind::Result,
        Page::Calculator,
        [8.0, 50.0, 744.0, 120.0],
    );
    let mut option = Event::at(EventKind::Option, Page::Settings, [0.0, 0.0, 760.0, 640.0]);
    option.option = Some(("palette".into(), OptionValue::Text("aurora".into())));
    let events: Vec<(f64, &Event)> = (0..13).map(|i| (0.05 * i as f64, &press)).collect();
    let mut f = Frame {
        events,
        dt: 1.0 / 60.0,
        ..Frame::sized(760.0, 640.0)
    };
    let pulsing = ok(theme.draw(LayerKind::Background, &living, &f));
    // A number key's pulse is one ray, drawn into the aurora's mask; and
    // while one plays, thirty pictures a second.
    assert_eq!(pulsing.list.ops.len(), standing + 13);
    assert_eq!(pulsing.again, Some(0.032));
    let mut times = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        ok(theme.draw(LayerKind::Background, &living, &f));
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let background_ms = median(times);
    // A result's is a ray and the light it spreads round it; a new
    // palette sends four rays, one after another.
    f.events = vec![(0.2, &result), (0.4, &option)];
    assert_eq!(
        ok(theme.draw(LayerKind::Background, &living, &f))
            .list
            .ops
            .len(),
        standing + 2 + 4
    );
    f.events = vec![(0.1, &option)];
    assert_eq!(
        ok(theme.draw(LayerKind::Background, &living, &f))
            .list
            .ops
            .len(),
        standing + 2
    );

    // ---- Keypad: the cascade, a ripple, the pointer's light.
    let mut cells = keypad_cells();
    let pad_rect = [0.0, 0.0, 355.0, 355.0];
    let show = Event::at(EventKind::Show, Page::Calculator, pad_rect);
    fn keys(cells: &[KeyCell]) -> Keys<'_> {
        Keys {
            pad: 1,
            layout: 1,
            cells,
        }
    }
    let f = Frame {
        events: vec![(0.1, &show)],
        keys: Some(keys(&cells)),
        ..Frame::sized(355.0, 355.0)
    };
    let cascading = ok(theme.draw(LayerKind::Keypad, &living, &f));
    assert_eq!(cascading.again, Some(0.0));
    assert_eq!(cascading.places.len(), 24);
    // The first key is on its way; the last hasn't started.
    assert!(
        matches!(cascading.places[0], Some(p) if p.opacity > 0.0 && p.opacity < 1.0 && p.dy > 0.0)
    );
    assert_eq!(cascading.places[23].map(|p| p.opacity), Some(0.0));
    let f = Frame {
        events: vec![(1.4, &show)],
        keys: Some(keys(&cells)),
        ..Frame::sized(355.0, 355.0)
    };
    let landed = ok(theme.draw(LayerKind::Keypad, &living, &f));
    assert_eq!((landed.again, landed.list.ops.len()), (None, 0));
    assert!(landed.places.iter().all(Option::is_none));
    cells[14].hovered = true;
    let f = Frame {
        events: vec![(0.2, &press)],
        pointer: Some((60.0, 330.0)),
        keys: Some(keys(&cells)),
        ..Frame::sized(355.0, 355.0)
    };
    let lit = ok(theme.draw(LayerKind::Keypad, &living, &f));
    assert_eq!(lit.again, Some(0.0));
    let strokes = lit
        .list
        .ops
        .iter()
        .filter(|op| matches!(op, Op::Stroke { .. }))
        .count();
    assert!(strokes >= 6, "{strokes}");
    let mut times = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        ok(theme.draw(LayerKind::Keypad, &living, &f));
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let keypad_ms = median(times);

    // ---- Display: at rest, and each change mid-way.
    let (now, old) = (glyphs(9, 500.0), glyphs(4, 600.0));
    let value = |version: u64, error: bool, change: Option<(ChangeKind, f64)>| DisplayValue {
        readout: 1,
        version,
        text: "123456789",
        glyphs: &now,
        band: [0.0, 26.0, 744.0, 48.0],
        error,
        align_end: true,
        role: Role::Calculator,
        change: change.map(|(kind, age)| (kind, age, 9)),
        previous: change.map(|_| &old),
    };
    let display = |ctx: &Ctx, v: DisplayValue| {
        let f = Frame {
            value: Some(v),
            ..Frame::sized(744.0, 120.0)
        };
        ok(theme.draw(LayerKind::Display, ctx, &f))
    };
    let rest = display(&living, value(1, false, None));
    assert_eq!(rest.again, None);
    let count = |d: &Drawn, previous: bool| {
        d.list
            .ops
            .iter()
            .filter(|op| matches!(op, Op::Glyph { previous: p, .. } if *p == previous))
            .count()
    };
    // In the dark: the glow's copy and the masked digits.
    assert_eq!(count(&rest, false), 18);
    assert!(rest.list.ops.iter().any(|op| matches!(op, Op::PushBlur(_))));
    assert!(
        rest.list
            .ops
            .iter()
            .any(|op| matches!(op, Op::PushMask(MaskMode::Alpha)))
    );
    let light = display(&aurora_ctx(false, "aurora", true), value(1, false, None));
    assert_eq!(count(&light, false), 9);
    let mut version = 1;
    for (kind, age) in [
        (ChangeKind::Typing, 0.1),
        (ChangeKind::Result, 0.3),
        (ChangeKind::Result, 0.7),
        (ChangeKind::Replace, 0.1),
        (ChangeKind::Error, 0.2),
    ] {
        version += 1;
        let d = display(
            &living,
            value(version, kind == ChangeKind::Error, Some((kind, age))),
        );
        assert_eq!(d.again, Some(0.0), "{kind:?}");
        assert_eq!(
            count(&d, true),
            if kind == ChangeKind::Replace { 4 } else { 0 }
        );
    }
    // A change that has played out: one more picture, at rest.
    let done = display(&living, value(20, false, Some((ChangeKind::Typing, 2.0))));
    assert_eq!(done.again, None);
    let mut times = Vec::new();
    for i in 0..200 {
        let v = value(
            30,
            false,
            Some((ChangeKind::Result, 0.3 + i as f64 * 0.001)),
        );
        let f = Frame {
            value: Some(v),
            ..Frame::sized(744.0, 120.0)
        };
        let t = Instant::now();
        ok(theme.draw(LayerKind::Display, &living, &f));
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let display_ms = median(times);

    // ---- The palette tiles.
    let option = theme
        .def
        .options
        .iter()
        .find(|o| o.id == "palette")
        .unwrap();
    for choice in [
        "aurora", "ember", "abyss", "orchard", "graphite", "system", "custom",
    ] {
        let tile = theme.preview(option, choice, &living).unwrap();
        assert_eq!(tile.ops.len(), 9, "{choice}");
    }

    println!(
        "aurora, Luau per frame (median of 200): background with 13 pulses {background_ms:.3} ms, \
         keypad with pointer and ripple {keypad_ms:.3} ms, display mid-result {display_ms:.3} ms"
    );
    // A hook had 8 ms a frame before GMNB stopped timing them; a frame is
    // a small part of it.
    let limit = 8.0;
    assert!(background_ms < limit / 4.0 && keypad_ms < limit / 4.0 && display_ms < limit / 4.0);
    let notes = theme.take_draw_notes();
    assert!(notes.is_empty(), "{notes:?}");
}
