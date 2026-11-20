//! Round 0, area F: Sprinkles is a real 0.3 theme (its folder is the same
//! files in v0.3.0 and here) that uses none of the removed calls: images, an
//! animation, two pictures it fills (`gmnb.pixels`), `place`, an overlay,
//! previews, a `sound` hook, options and a style. This runs it through
//! style, every layer over forty frames on a clock the test holds, every
//! flavour's tile and a run of sound events, and writes a line for each: a
//! hash of what was drawn and of the pixels each picture op shows.
//!
//! Like api_diff.rs it uses only what v0.3.0 has, apart from the one function
//! between the markers below (the picture an op shows: a draw's own version
//! here, the latest at replay in 0.3), so the file is copied into a checkout
//! of v0.3.0 with that function swapped, run there and here with
//! `GMNB_SPRINKLES_OUT=<file>`, and the files compared.
//!
//! Not a test of anything on its own: ignored (`-- --ignored`).

use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Duration;

use gmnb_theme::draw::Op;
use gmnb_theme::events::{Cause, Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind,
    Role,
};
use gmnb_theme::theme::{OptionKind, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn describe(width: u32, height: u32, pixels: &[u8]) -> String {
    format!("{width}x{height}:{:016x}", fnv(pixels))
}

// V4-BEGIN
/// The picture a drawn op shows of a picture the theme fills.
fn shown(_theme: &Theme, op: &Op) -> Option<String> {
    match op {
        Op::Image {
            canvas: Some(c), ..
        }
        | Op::Tile {
            canvas: Some(c), ..
        } => Some(describe(c.width, c.height, &c.pixels[..])),
        _ => None,
    }
}
// V4-END

/// An op as text, but for the version a picture op carries (0.4's).
fn text(op: &Op) -> String {
    match op {
        Op::Image {
            image,
            rect,
            filter,
            ..
        } => format!("Image {{ {image:?} {rect:?} {filter:?} }}"),
        Op::Tile {
            image,
            rect,
            filter,
            ..
        } => format!("Tile {{ {image:?} {rect:?} {filter:?} }}"),
        op => format!("{op:?}"),
    }
}

fn summary(theme: &Theme, drawn: &Result<Drawn, Failure>, verbose: bool, out: &mut String) {
    match drawn {
        Err(e) => {
            let _ = writeln!(out, "  failed {e:?}");
        }
        Ok(d) => {
            let mut all = String::new();
            let mut pictures = String::new();
            for op in &d.list.ops {
                all.push_str(&text(op));
                all.push('\n');
                if let Some(p) = shown(theme, op) {
                    pictures.push_str(&p);
                    pictures.push(',');
                }
                if verbose {
                    let _ = writeln!(out, "    {}", text(op));
                }
            }
            let _ = writeln!(
                out,
                "  ops {} {:016x} pictures {:016x} {} again {:?} due {:?} retry {:?} offscreen {} places {:016x}",
                d.list.ops.len(),
                fnv(all.as_bytes()),
                fnv(pictures.as_bytes()),
                pictures.matches(',').count(),
                d.again,
                d.due,
                d.retry,
                d.offscreen,
                fnv(format!("{:?}", d.places).as_bytes())
            );
        }
    }
}

fn cells() -> Vec<KeyCell> {
    let kinds = [
        KeyKind::Func,
        KeyKind::Func,
        KeyKind::Func,
        KeyKind::Operator,
        KeyKind::Number,
        KeyKind::Number,
        KeyKind::Number,
        KeyKind::Operator,
        KeyKind::Number,
        KeyKind::Number,
        KeyKind::Number,
        KeyKind::Operator,
        KeyKind::Number,
        KeyKind::Number,
        KeyKind::Number,
        KeyKind::Operator,
        KeyKind::Toggle,
        KeyKind::Number,
        KeyKind::Other,
        KeyKind::Equals,
    ];
    kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| KeyCell {
            id: Some(i as u32 + 1),
            kind: *kind,
            rect: [(i % 4) as f32 * 76.0, (i / 4) as f32 * 52.0, 72.0, 48.0],
            row: (i / 4) as i32,
            col: (i % 4) as i32,
            radius: 6.0,
            enabled: i != 18,
            hovered: i == 5,
            pressed: i == 9,
            checked: i == 16,
        })
        .collect()
}

#[test]
#[ignore = "run for the file it writes, on two builds"]
fn what_sprinkles_does() {
    let verbose = std::env::var_os("GMNB_SPRINKLES_VERBOSE").is_some();
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/gmnb/themes/sprinkles");
    let limits = Limits {
        load: Duration::from_secs(60),
        style: Duration::from_secs(60),
        frame: Duration::from_secs(60),
        place: Duration::from_secs(60),
        preview: Duration::from_secs(60),
        visible: Duration::from_secs(60),
        action: Duration::from_secs(60),
        ..Limits::default()
    };
    let mut out = String::new();
    let mut theme =
        Theme::load(Source::folder("sprinkles", &folder), limits).unwrap_or_else(|e| panic!("{e}"));
    let _ = writeln!(out, "notes {:?}", theme.notes);
    let _ = writeln!(
        out,
        "options {:?}",
        theme
            .def
            .options
            .iter()
            .map(|o| (o.id.clone(), o.label.clone(), o.default.clone()))
            .collect::<Vec<_>>()
    );
    let clock = Rc::new(Cell::new(0.0));
    let held = clock.clone();
    theme.api().set_clock(Rc::new(move || held.get()));

    let cells = cells();
    let glyphs = Glyphs {
        glyphs: (0..5)
            .map(|i| GlyphBox {
                x: 200.0 + i as f32 * 22.0,
                y: 10.0,
                w: 20.0,
                h: 40.0,
            })
            .collect(),
        size: 40.0,
        rect: [200.0, 10.0, 110.0, 40.0],
    };
    let before = Glyphs {
        glyphs: glyphs.glyphs[..4].to_vec(),
        size: 40.0,
        rect: [200.0, 10.0, 88.0, 40.0],
    };
    let press = Event {
        source: Some(PressSource::Key),
        via: Some(Via::Pointer),
        key: Some((Some(6), KeyKind::Number)),
        ..Event::at(EventKind::Press, Page::Calculator, [76.0, 52.0, 72.0, 48.0])
    };
    let result = Event {
        cause: Some(Cause::Equals),
        ..Event::at(EventKind::Result, Page::Calculator, [0.0, 0.0, 300.0, 60.0])
    };
    let show = Event::at(EventKind::Show, Page::Calculator, [0.0, 0.0, 300.0, 240.0]);

    let flavours = [
        "strawberry",
        "blueberry",
        "matcha",
        "lemon",
        "caramel",
        "system",
        "custom",
    ];
    for dark in [false, true] {
        for opacity in [1.0f32, 0.5] {
            for flavour in flavours {
                let mut options = std::collections::BTreeMap::new();
                for o in &theme.def.options {
                    if let Some(v) = &o.default {
                        options.insert(o.id.clone(), v.clone());
                    }
                }
                options.insert("flavour".into(), OptionValue::Text(flavour.into()));
                let ctx = Ctx {
                    dark,
                    opacity,
                    accent: Some([0.21, 0.52, 0.89]),
                    options,
                    ..Ctx::default()
                };
                let _ = writeln!(out, "== dark {dark} opacity {opacity} flavour {flavour}");
                match theme.style(&ctx) {
                    Ok(r) => {
                        let _ = writeln!(
                            out,
                            "style {:016x} notes {:?}",
                            fnv(format!("{:?}", r.style).as_bytes()),
                            r.notes
                        );
                    }
                    Err(e) => {
                        let _ = writeln!(out, "style failed {e:?}");
                    }
                }
                for option in &theme.def.options {
                    let _ = writeln!(out, "visible {} {}", option.id, theme.visible(option, &ctx));
                }
                // Each frame holds the last as a layer holds its list.
                let mut last: [Option<Result<Drawn, Failure>>; 4] = [None, None, None, None];
                for step in 0..=40 {
                    let time = f64::from(step) * 0.05;
                    clock.set(time);
                    for (n, kind) in [
                        LayerKind::Background,
                        LayerKind::Keypad,
                        LayerKind::Display,
                        LayerKind::Overlay,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let mut f = Frame::sized(
                            if kind == LayerKind::Keypad {
                                300.0
                            } else {
                                760.0
                            },
                            if kind == LayerKind::Keypad {
                                260.0
                            } else {
                                640.0
                            },
                        );
                        f.time = time;
                        f.dt = 0.05;
                        f.pointer = Some((120.0, 80.0));
                        f.events = vec![(0.2, &press), (0.5, &result), (0.1, &show)];
                        match kind {
                            LayerKind::Keypad => {
                                f.keys = Some(Keys {
                                    pad: 1,
                                    layout: 1,
                                    cells: &cells,
                                })
                            }
                            LayerKind::Display => {
                                f.value = Some(DisplayValue {
                                    readout: 1,
                                    version: 1,
                                    text: "12345",
                                    glyphs: &glyphs,
                                    band: [0.0, 0.0, 760.0, 70.0],
                                    error: false,
                                    align_end: true,
                                    role: Role::Calculator,
                                    change: Some((ChangeKind::Typing, time, 1)),
                                    previous: Some(&before),
                                })
                            }
                            _ => {}
                        }
                        let drawn = theme.draw(kind, &ctx, &f);
                        let _ = writeln!(out, "{kind:?} t {time:.2}");
                        summary(&theme, &drawn, verbose, &mut out);
                        // (The previous frame is let go when this is in hand.)
                        last[n] = Some(drawn);
                        for line in theme.take_log() {
                            let _ = writeln!(out, "  log: {line}");
                        }
                        for note in theme.take_draw_notes() {
                            let _ = writeln!(out, "  note: {} {}", note.path, note.message);
                        }
                    }
                }
                drop(last);
                // The tiles.
                for option in &theme.def.options {
                    if let OptionKind::Choice {
                        choices,
                        preview: Some(_),
                        ..
                    } = &option.kind
                    {
                        for c in choices {
                            clock.set(10.0);
                            let r = theme.preview(option, &c.id, &ctx);
                            let _ = writeln!(out, "preview {} {}", option.id, c.id);
                            match r {
                                Ok(list) => {
                                    let mut all = String::new();
                                    let mut pics = String::new();
                                    for op in &list.ops {
                                        all.push_str(&text(op));
                                        if let Some(p) = shown(&theme, op) {
                                            pics.push_str(&p);
                                        }
                                    }
                                    let _ = writeln!(
                                        out,
                                        "  ops {} {:016x} pictures {:016x}",
                                        list.ops.len(),
                                        fnv(all.as_bytes()),
                                        fnv(pics.as_bytes())
                                    );
                                }
                                Err(e) => {
                                    let _ = writeln!(out, "  failed {e:?}");
                                }
                            }
                        }
                    }
                }
                // Sounds: every kind of event.
                let sounds = [
                    Event {
                        key: Some((Some(6), KeyKind::Number)),
                        source: Some(PressSource::Key),
                        ..Event::at(EventKind::Press, Page::Calculator, [0.0, 0.0, 70.0, 40.0])
                    },
                    Event {
                        key: Some((Some(20), KeyKind::Equals)),
                        source: Some(PressSource::Key),
                        ..Event::at(
                            EventKind::Press,
                            Page::Calculator,
                            [200.0, 200.0, 70.0, 40.0],
                        )
                    },
                    Event {
                        cause: Some(Cause::Equals),
                        ..Event::at(EventKind::Result, Page::Calculator, [0.0, 0.0, 300.0, 60.0])
                    },
                    Event::at(EventKind::Error, Page::Calculator, [0.0, 0.0, 300.0, 60.0]),
                    Event::at(EventKind::Mode, Page::Converter, [0.0, 0.0, 300.0, 60.0]),
                ];
                for e in &sounds {
                    let r = theme.sound_choice(e, 0.25, &ctx);
                    let _ = writeln!(out, "sound {:?} {:?}", e.kind, r);
                }
            }
        }
    }
    let _ = writeln!(out, "hooks {:?}", theme.hooks());
    match std::env::var_os("GMNB_SPRINKLES_OUT") {
        Some(path) => std::fs::write(path, out).unwrap(),
        None => println!("{out}"),
    }
}

/// A picture one layer sets and another draws, the drawing layer's list
/// standing (it asked for nothing more): what that list shows once the other
/// layer sets the picture again. v0.3.0's replay looked the picture up when
/// the list was painted (the latest); here the list carries the version it
/// drew.
#[test]
#[ignore = "run for the file it writes, on two builds"]
fn what_a_standing_list_shows() {
    let dir = std::env::temp_dir().join(format!("gmnb-standing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        r#"
local c = gmnb.pixels(2, 1)
local a, b = buffer.create(8), buffer.create(8)
buffer.writeu32(a, 0, 0xff0000ff) buffer.writeu32(a, 4, 0xff0000ff)
buffer.writeu32(b, 0, 0xff00ff00) buffer.writeu32(b, 4, 0xff00ff00)
local sets = 0
return { api = 1, name = 'T', layers = {
	overlay = { draw = function(draw, frame)
		sets += 1
		print("set", sets, c:set(if sets == 1 then a else b))
	end },
	background = { draw = function(draw, frame)
		draw:image(c, 0, 0, 20, 10, { filter = "nearest" })
	end },
} }"#,
    )
    .unwrap();
    let theme = Theme::load(
        Source::folder("t", &dir),
        Limits {
            frame: Duration::from_secs(60),
            ..Limits::default()
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let clock = Rc::new(Cell::new(0.0));
    let held = clock.clone();
    theme.api().set_clock(Rc::new(move || held.get()));
    let ctx = Ctx::default();
    let frame = Frame::sized(40.0, 40.0);
    let mut out = String::new();
    clock.set(1.0);
    let _ = theme.draw(LayerKind::Overlay, &ctx, &frame);
    let standing = theme.draw(LayerKind::Background, &ctx, &frame);
    // The background's list stands; the overlay sets the picture again.
    clock.set(2.0);
    let _ = theme.draw(LayerKind::Overlay, &ctx, &frame);
    let _ = writeln!(out, "{:?}", theme.take_log());
    if let Ok(d) = &standing {
        for op in &d.list.ops {
            let _ = writeln!(out, "the standing list shows {:?}", shown(&theme, op));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    match std::env::var_os("GMNB_STANDING_OUT") {
        Some(path) => std::fs::write(path, out).unwrap(),
        None => println!("{out}"),
    }
}
