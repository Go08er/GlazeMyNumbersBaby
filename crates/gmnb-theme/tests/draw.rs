//! The drawing layers without a toolkit: the draw API and its display
//! list, every cap hit on purpose, the frame a hook is told, `place`,
//! previews, pictures, and the built-in themes' layers in the real engine
//! (docs/theming.md, "Drawing" and "Limits").

mod common;

use std::rc::Rc;
use std::time::{Duration, Instant};

use gmnb_theme::draw::{self, BlendMode, FillRule, LineCap, LineJoin, MaskMode, Op};
use gmnb_theme::events::{Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind,
    Placement, Role,
};
use gmnb_theme::path::Segment;
use gmnb_theme::picture::ImageId;
use gmnb_theme::theme::{OptionKind, Source, Theme};
use gmnb_theme::types::*;
use gmnb_theme::{Ctx, Limits, OptionValue, TextMeasure, ThemeError};

/// Limits whose deadlines can't be what fails a test that isn't about
/// time: the machine these run on is shared.
fn patient() -> Limits {
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(20),
        frame: Duration::from_secs(20),
        place: Duration::from_secs(20),
        preview: Duration::from_secs(20),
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
    // A folder of its own for each call: the tests run at once, and some
    // share a name (one's clean-up took another's folder, which failed at
    // the write of its theme now and then).
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("gmnb-draw-{}-{name}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

fn load_in(d: &Dir, source: &str, limits: Limits) -> Theme {
    // The stills the tests draw (`grainN.png`, N × N): headers alone, as
    // only a header is read when a theme asks for a picture, and nothing is
    // decoded while a hook records. (They were `gmnb.noise`'s pictures
    // until 0.4: stills too, of the same sizes.)
    for side in [8, 16, 512] {
        let name = format!("grain{side}.png");
        if source.contains(&name) {
            std::fs::write(d.0.join(name), png_header(side, side)).unwrap();
        }
    }
    std::fs::write(d.0.join("theme.luau"), source).unwrap();
    Theme::load(Source::folder("t", &d.0), limits).unwrap()
}

fn load(name: &str, source: &str) -> (Theme, Dir) {
    let d = dir(name);
    let theme = load_in(&d, source, patient());
    (theme, d)
}

/// A theme whose background layer's `draw` is `body` (with `draw` and
/// `frame` in scope), after `top` at the file's top level.
fn background(name: &str, top: &str, body: &str) -> (Theme, Dir) {
    let source = format!(
        "{top}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n{body}\nend }} }} }}"
    );
    load(name, &source)
}

fn frame() -> Frame<'static> {
    Frame::sized(400.0, 300.0)
}

fn run(theme: &Theme) -> Result<Drawn, Failure> {
    theme.draw(LayerKind::Background, &Ctx::default(), &frame())
}

fn ops(theme: &Theme) -> Vec<Op> {
    run(theme).unwrap().list.ops
}

fn message(failure: Failure) -> String {
    match failure {
        Failure::Failed(e) => e.to_string(),
        Failure::Off => "off".into(),
    }
}

fn color(hex: &str) -> Paint {
    Paint::Color(gmnb_theme::check::parse_hex(hex).unwrap())
}

// ---- The calls -----------------------------------------------------------------

/// `draw:tile` reads one option, `filter` (hard pixels on a screen of
/// more pixels than the window's), and is smooth without it.
#[test]
fn a_tile_takes_its_filter_and_nothing_else() {
    let (theme, _d) = background(
        "tile-filter",
        "local grain = gmnb.image(\"grain8.png\")",
        r#"
        draw:tile(grain, 0, 0, 40, 30, { filter = "nearest", time = 3, loop = false })
        draw:tile(grain, 0, 0, 40, 30, {})
        draw:tile(grain, 0, 0, 40, 30)
        "#,
    );
    let filters: Vec<draw::Filter> = ops(&theme)
        .iter()
        .filter_map(|op| match op {
            Op::Tile { filter, .. } => Some(*filter),
            _ => None,
        })
        .collect();
    use draw::Filter::{Linear, Nearest};
    assert_eq!(filters, [Nearest, Linear, Linear]);
    let (theme, _d) = background(
        "tile-bad-filter",
        "local grain = gmnb.image(\"grain8.png\")",
        r#"draw:tile(grain, 0, 0, 40, 30, { filter = "blurry" })"#,
    );
    assert!(run(&theme).is_err());
}

#[test]
fn every_call_records_its_operation() {
    let (theme, _d) = background(
        "calls",
        "local grain = gmnb.image(\"grain8.png\")",
        r##"
        draw:rect(1, 2, 30, 40, "#ff0000")
        draw:rounded_rect(1, 2, 30, 40, { 1, 2, 3, 4 }, { r = 0, g = 1, b = 0, a = 0.5 })
        draw:circle(50, 60, 7, gmnb.linear({ angle = 90, colors = { "#000000", "#ffffff" } }))
        local p = gmnb.path():move_to(0, 0):line_to(10, 0):quad_to(15, 5, 10, 10)
            :curve_to(8, 12, 2, 12, 0, 10):close():rect(1, 1, 2, 2):rounded_rect(0, 0, 9, 9, 3):circle(5, 5, 2)
        draw:fill(p, "#0000ff", "even-odd")
        draw:stroke(gmnb.svg_path("M6 12.5h12"),
            { width = 2, cap = "round", join = "bevel", dash = { 4, 2 }, dash_offset = 1 }, "#00ff00")
        draw:stroke(p, 1.5, "#00ff00")
        draw:border(0, 0, 20, 20, 4, 2, "#123456")
        draw:shadow(0, 0, 20, 20, 4, { y = 2, blur = 6, color = "#00000080" })
        draw:shadow(0, 0, 20, 20, 0, { inset = true, spread = 1, color = "#ffffff" })
        draw:text("12", 5, 6, { size = 20, weight = 700 }, "#ffffff")
        draw:image(grain, 0, 0, 16, 16)
        draw:tile(grain, 0, 0, 400, 300)
        draw:push_clip(0, 0, 10, 10)
        draw:push_clip(0, 0, 10, 10, 3)
        draw:push_opacity(0.5)
        draw:push_blur(4)
        draw:push_shadow({ { blur = 3, color = "#000000" } })
        draw:pop() draw:pop() draw:pop() draw:pop() draw:pop()
        draw:push_mask("luminance")
        draw:rect(0, 0, 1, 1, "#ffffff")
        draw:pop()
        draw:rect(0, 0, 1, 1, "#ff0000")
        draw:pop()
        draw:push_blend("screen")
        draw:pop()
        draw:pop()
        draw:save()
        draw:translate(3, 4)
        draw:scale(2)
        draw:scale(2, 3)
        draw:rotate(45)
        draw:restore()
        return 0.5
        "##,
    );
    let drawn = run(&theme).unwrap();
    assert_eq!(drawn.again, Some(0.5));
    let ops = drawn.list.ops;
    let rect = [1.0, 2.0, 30.0, 40.0];
    assert_eq!(
        ops[0],
        Op::Rect {
            rect,
            paint: color("#ff0000")
        }
    );
    assert_eq!(
        ops[1],
        Op::RoundedRect {
            rect,
            radius: Radius([1.0, 2.0, 3.0, 4.0]),
            paint: Paint::Color([0.0, 1.0, 0.0, 0.5]),
        }
    );
    let Op::Circle {
        center,
        radius,
        paint: Paint::Gradient(g),
    } = &ops[2]
    else {
        panic!("{:?}", ops[2]);
    };
    assert_eq!((*center, *radius), ([50.0, 60.0], 7.0));
    assert_eq!((g.kind, g.angle), (GradientKind::Linear, 90.0));
    assert_eq!(g.colors, [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]]);
    assert_eq!(g.stops, [0.0, 1.0]);
    let Op::Fill { path, paint, rule } = &ops[3] else {
        panic!("{:?}", ops[3]);
    };
    assert_eq!((paint, *rule), (&color("#0000ff"), FillRule::EvenOdd));
    assert_eq!(
        path.segments,
        [
            Segment::MoveTo(0.0, 0.0),
            Segment::LineTo(10.0, 0.0),
            Segment::QuadTo(15.0, 5.0, 10.0, 10.0),
            Segment::CurveTo(8.0, 12.0, 2.0, 12.0, 0.0, 10.0),
            Segment::Close,
            Segment::Rect(1.0, 1.0, 2.0, 2.0),
            Segment::RoundedRect(0.0, 0.0, 9.0, 9.0, Radius::all(3.0)),
            Segment::Circle(5.0, 5.0, 2.0),
        ]
    );
    let Op::Stroke { path, stroke, .. } = &ops[4] else {
        panic!("{:?}", ops[4]);
    };
    assert_eq!(path.segments, [Segment::Svg(Rc::from("M6 12.5h12"))]);
    assert_eq!(
        *stroke,
        draw::Stroke {
            width: 2.0,
            cap: LineCap::Round,
            join: LineJoin::Bevel,
            dash: vec![4.0, 2.0],
            dash_offset: 1.0,
        }
    );
    assert!(
        matches!(&ops[5], Op::Stroke { stroke, .. } if stroke.width == 1.5 && stroke.dash.is_empty())
    );
    assert_eq!(
        ops[6],
        Op::Border {
            rect: [0.0, 0.0, 20.0, 20.0],
            radius: Radius::all(4.0),
            width: 2.0,
            color: gmnb_theme::check::parse_hex("#123456").unwrap(),
        }
    );
    assert!(
        matches!(&ops[7], Op::Shadow { shadow, .. } if !shadow.inset && shadow.blur == 6.0 && shadow.y == 2.0)
    );
    assert!(matches!(&ops[8], Op::Shadow { shadow, .. } if shadow.inset && shadow.spread == 1.0));
    let Op::Text { text, at, font, .. } = &ops[9] else {
        panic!("{:?}", ops[9]);
    };
    assert_eq!((text.as_str(), *at), ("12", [5.0, 6.0]));
    assert_eq!((font.size, font.weight), (20.0, 700.0));
    assert_eq!(
        ops[10],
        Op::Image {
            image: ImageId(0),
            rect: [0.0, 0.0, 16.0, 16.0],
            filter: draw::Filter::Trilinear,
            canvas: None,
        }
    );
    assert_eq!(
        ops[11],
        Op::Tile {
            image: ImageId(0),
            rect: [0.0, 0.0, 400.0, 300.0],
            filter: draw::Filter::Linear,
            canvas: None,
        }
    );
    assert_eq!(
        ops[12..22],
        [
            Op::PushClip {
                rect: [0.0, 0.0, 10.0, 10.0],
                radius: None
            },
            Op::PushClip {
                rect: [0.0, 0.0, 10.0, 10.0],
                radius: Some(Radius::all(3.0))
            },
            Op::PushOpacity(0.5),
            Op::PushBlur(4.0),
            Op::PushShadow(vec![Shadow {
                x: 0.0,
                y: 0.0,
                blur: 3.0,
                spread: 0.0,
                color: [0.0, 0.0, 0.0, 1.0],
                inset: false
            }]),
            Op::Pop,
            Op::Pop,
            Op::Pop,
            Op::Pop,
            Op::Pop,
        ]
    );
    assert_eq!(ops[22], Op::PushMask(MaskMode::Luminance));
    assert_eq!((&ops[24], &ops[26]), (&Op::Pop, &Op::Pop));
    assert_eq!(
        ops[27..],
        [
            Op::PushBlend(BlendMode::Screen),
            Op::Pop,
            Op::Pop,
            Op::Save,
            Op::Translate(3.0, 4.0),
            Op::Scale(2.0, 2.0),
            Op::Scale(2.0, 3.0),
            Op::Rotate(45.0),
            Op::Restore,
        ]
    );
    assert!(theme.take_draw_notes().is_empty());
}

#[test]
fn gradients_are_placed_in_pixels_or_by_fractions() {
    let (theme, _d) = background(
        "gradients",
        "",
        r##"
        draw:rect(0, 0, 9, 9, gmnb.linear({ from = { 0, 1 }, to = { 2, 3 }, colors = { "#000000", "#ffffff" } }))
        draw:rect(0, 0, 9, 9, gmnb.radial({ center = { 4, 5 }, radius = 6, radius_y = 7,
            colors = { "#000000", "#ff0000", "#ffffff" }, stops = { 0, 0.25, 1 } }))
        draw:rect(0, 0, 9, 9, gmnb.radial({ at = { 0.25, 0.75 }, radius = "closest-side", colors = { "#000000", "#ffffff" } }))
        draw:rect(0, 0, 9, 9, gmnb.conic({ center = { 4, 5 }, angle = 30, colors = { "#000000", "#ffffff" } }))
        -- Written by hand, with its colours any way a colour can be given.
        draw:rect(0, 0, 9, 9, { kind = "linear", colors = { "#000", { r = 1, g = 1, b = 1 } } })
        "##,
    );
    let ops = ops(&theme);
    let g = |i: usize| match &ops[i] {
        Op::Rect {
            paint: Paint::Gradient(g),
            ..
        } => g.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (g(0).pixels.from, g(0).pixels.to),
        (Some([0.0, 1.0]), Some([2.0, 3.0]))
    );
    assert_eq!(
        (g(1).pixels.center, g(1).pixels.radius, g(1).pixels.radius_y),
        (Some([4.0, 5.0]), Some(6.0), Some(7.0))
    );
    assert_eq!(g(1).stops, [0.0, 0.25, 1.0]);
    assert_eq!((g(2).at, g(2).extent), ([0.25, 0.75], Extent::ClosestSide));
    assert!(g(2).pixels.is_empty());
    assert_eq!(
        (g(3).kind, g(3).angle, g(3).pixels.center),
        (GradientKind::Conic, 30.0, Some([4.0, 5.0]))
    );
    assert_eq!(g(4).colors, [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]]);
    assert_eq!((g(4).angle, g(4).stops.clone()), (180.0, vec![0.0, 1.0]));
}

#[test]
fn a_picture_is_sampled_as_its_options_say() {
    let (theme, _d) = background(
        "filter",
        "local grain = gmnb.image(\"grain8.png\")",
        r##"
        draw:image(grain, 0, 0, 16, 16, { filter = "nearest" })
        draw:image(grain, 0, 0, 16, 16, { filter = "linear", time = 1.5, loop = false })
        draw:image(grain, 0, 0, 16, 16, {})
        "##,
    );
    let filters: Vec<draw::Filter> = ops(&theme)
        .iter()
        .map(|op| match op {
            Op::Image { filter, .. } => *filter,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        filters,
        [
            draw::Filter::Nearest,
            draw::Filter::Linear,
            draw::Filter::Trilinear
        ]
    );
    let (theme, _d) = background(
        "badfilter",
        "local grain = gmnb.image(\"grain8.png\")",
        "draw:image(grain, 0, 0, 16, 16, { filter = 'cubic' })",
    );
    assert!(message(run(&theme).unwrap_err()).contains("expected one of"));
}

#[test]
fn what_a_hook_returns_is_when_it_runs_again() {
    for (body, again) in [
        ("return nil", None),
        ("", None),
        ("return 0", Some(0.0)),
        ("return 1 / 15", Some(1.0 / 15.0)),
        // Anything else is "this picture stands".
        ("return true", None),
        ("return 'soon'", None),
    ] {
        let (theme, _d) = background("again", "", body);
        assert_eq!(run(&theme).unwrap().again, again, "{body}");
    }
}

// ---- Arguments -------------------------------------------------------------------

#[test]
fn wrong_arguments_are_errors_with_the_call_named() {
    for (call, expect) in [
        ("draw:rect(0, 0, 1, 1, '#zzz')", "draw:rect: a colour is"),
        ("draw:rect(0, 0, 1, 1)", "draw:rect: expected a paint"),
        ("draw:rect(0, 0, 1, 1, { r = 1 })", "needs r, g and b"),
        ("draw:rect(0/0, 0, 1, 1, '#fff')", "isn't finite"),
        (
            "draw:rect(0, 0, 1, 1, { kind = 'spiral', colors = {} })",
            "linear, radial or conic",
        ),
        (
            "draw:rect(0, 0, 1, 1, { kind = 'linear', colors = { '#fff' } })",
            "2 to 16",
        ),
        (
            "draw:rect(0, 0, 1, 1, { kind = 'linear', colors = { '#fff', '#000' }, stops = { 1, 0 } })",
            "never decrease",
        ),
        (
            "draw:rect(0, 0, 1, 1, { kind = 'linear', colors = { '#fff', '#000' }, stops = { 0 } })",
            "one per colour",
        ),
        (
            "draw:rounded_rect(0, 0, 1, 1, { 1, 2 }, '#fff')",
            "a number, or four",
        ),
        ("draw:fill({ 99 }, '#fff')", "not a path"),
        ("draw:fill('M0 0', '#fff')", "expected a path"),
        ("draw:fill(gmnb.path(), '#fff', 'odd')", "expected one of"),
        ("draw:stroke(gmnb.path(), 0, '#fff')", "must be above 0"),
        (
            "draw:stroke(gmnb.path(), { width = 1, cap = 'flat' }, '#fff')",
            "expected one of",
        ),
        ("draw:shadow(0, 0, 1, 1, 0, { blur = 2 })", "needs `color`"),
        ("draw:push_shadow({})", "0 shadows"),
        ("draw:push_mask('negative')", "expected one of"),
        ("draw:push_blend()", "expected one of"),
        ("draw:text(12, 0, 0, nil, '#fff')", "expected text"),
        ("draw:image(7, 0, 0, 1, 1)", "expected a picture"),
        (
            "draw:image({ id = 5 }, 0, 0, 1, 1)",
            "not a picture of this theme",
        ),
        (
            "draw:glyph({ index = 1 }, '#fff')",
            "isn't one of the value's 0",
        ),
        ("draw:pop()", "nothing is pushed"),
        ("draw:restore()", "nothing is saved"),
        ("draw:save() draw:pop()", "restore it first"),
        ("draw:push_opacity(1) draw:restore()", "pop it first"),
        ("gmnb.path():line_to(1)", "path:line_to: expected numbers"),
        ("gmnb.svg_path('M0 0 Q1')", "gmnb.svg_path"),
        // (Removed in 0.4: media.rs.)
        (
            "gmnb.noise({ seed = 1 })",
            "gmnb.noise: removed in GMNB 0.4",
        ),
        (
            "draw:field(0, 0, 1, 1, {})",
            "draw:field: removed in GMNB 0.4",
        ),
    ] {
        let (theme, _d) = background("args", "", call);
        let failure = message(run(&theme).unwrap_err());
        assert!(failure.contains(expect), "{call}: {failure}");
        // The theme's own line is in the message.
        assert!(failure.contains("theme.luau"), "{call}: {failure}");
    }
}

#[test]
fn numbers_out_of_range_are_brought_into_range() {
    let (theme, _d) = background(
        "clamp",
        "",
        r##"
        draw:rect(0, 0, -5, 1e30, { r = 2, g = -1, b = 0.5, a = 7 })
        draw:push_opacity(3)
        draw:pop()
        draw:circle(0, 0, -4, "#fff")
        "##,
    );
    let ops = ops(&theme);
    assert_eq!(
        ops[0],
        Op::Rect {
            rect: [0.0, 0.0, 0.0, 1.0e7],
            paint: Paint::Color([1.0, 0.0, 0.5, 1.0]),
        }
    );
    assert_eq!(ops[1], Op::PushOpacity(1.0));
    assert!(matches!(ops[3], Op::Circle { radius, .. } if radius == 0.0));
}

/// Scales within the coordinates' range multiply: six of 10^7 are past a
/// float's, and the toolkit's software renderer, given that and a blur,
/// stopped drawing the whole window (Settings too). Past 10^14 together
/// a scale is refused; a save or a push gives back what it held.
#[test]
fn scales_one_inside_another_stay_within_what_can_be_drawn() {
    let (theme, _d) = background(
        "zoom",
        "",
        r##"
        draw:save()
        for _ = 1, 6 do draw:scale(1e7, 1e7) end
        draw:push_blur(4)
        draw:rect(0, 0, 1, 1, "#ff0000")
        draw:pop()
        draw:restore()
        "##,
    );
    let failed = message(run(&theme).unwrap_err());
    assert!(failed.contains("draw:scale"), "{failed}");
    // Two are 10^14: drawn. Each inside its own save, or its own push,
    // or one of a mask's two parts, any number of times: drawn.
    let (theme, _d) = background(
        "zoom-kept",
        "",
        r##"
        draw:save()
        draw:scale(1e7)
        draw:scale(-1e7, 0.5)
        draw:rect(0, 0, 1e-7, 1e-7, "#ff0000")
        draw:restore()
        for _ = 1, 20 do
            draw:save()
            draw:scale(1e7, 1e7)
            draw:restore()
            draw:push_opacity(0.5)
            draw:scale(1e7, 1e7)
            draw:pop()
            draw:push_mask()
            draw:scale(1e7, 1e7)
            draw:scale(1e7, 1e7)
            draw:pop()
            draw:scale(1e7, 1e7)
            draw:scale(1e7, 1e7)
            draw:pop()
        end
        draw:scale(1e7, 1e-3)
        draw:scale(0.5, 1e7)
        draw:scale(0.5)
        "##,
    );
    let ops = ops(&theme);
    assert_eq!(ops[1], Op::Scale(1.0e7, 1.0e7));
    assert_eq!(ops[2], Op::Scale(-1.0e7, 0.5));
    assert_eq!(*ops.last().unwrap(), Op::Scale(0.5, 0.5));
    // A scale that shrinks takes nothing back: the toolkit folds scales
    // that follow one another into one, and six of 10^7 after four of
    // 10^-7 would be past a float's range by themselves.
    let (theme, _d) = background(
        "zoom-folded",
        "",
        r##"
        for _ = 1, 4 do draw:scale(1e-7) end
        draw:translate(1, 1)
        for _ = 1, 6 do draw:scale(1e7) end
        draw:push_blur(4)
        draw:rect(0, 0, 1, 1, "#ff0000")
        draw:pop()
        "##,
    );
    let failed = message(run(&theme).unwrap_err());
    assert!(failed.contains("draw:scale"), "{failed}");
    // Whatever the scales, nothing is drawn more than 10^8 pixels from
    // the layer's origin: given a picture 10^11 across to shadow (a scale
    // of 10^4 and a rect of 10^7), the software renderer crashed.
    for (body, drawn) in [
        ("draw:scale(10) draw:rect(-1e7, 0, 1, 1e7, '#fff')", true),
        ("draw:scale(100) draw:rect(-1e7, 0, 1, 1, '#fff')", false),
        (
            "draw:scale(10) draw:push_shadow({ { blur = 4, color = '#000' } }) draw:rect(5e6, 0, 1e7, 1, '#fff') draw:pop()",
            false,
        ),
        ("draw:scale(1e4) draw:circle(0, 0, 1e5, '#fff')", false),
        ("draw:scale(1e4) draw:circle(9e3, 0, 1e3, '#fff')", true),
        (
            "draw:scale(1e3) draw:fill(gmnb.svg_path('M0 0 L9e5 0 L0 1 Z'), '#fff')",
            false,
        ),
        (
            "draw:scale(1e3) draw:fill(gmnb.svg_path('M0 0 L24 0 L0 24 Z'), '#fff')",
            true,
        ),
        // (A stroke from the window out to 9 x 10^7 on screen: within 0.3's
        // reach, past what GTK is handed of a shape since 16-G1, 2^22;
        // to 4 x 10^5, drawn.)
        (
            "draw:scale(1e3) draw:stroke(gmnb.path():move_to(0, 0):line_to(400, 0), 1, '#fff')",
            true,
        ),
        (
            "draw:scale(1e3) draw:stroke(gmnb.path():move_to(0, 0):line_to(9e4, 0), 1, '#fff')",
            false,
        ),
        (
            "draw:scale(1e3) draw:stroke(gmnb.path():move_to(0, 0):line_to(1e5, 1), 2, '#fff')",
            false,
        ),
        (
            "draw:scale(1e4) draw:text('8', 1e4, 0, { size = 20 }, '#fff')",
            false,
        ),
        (
            "draw:scale(1e5) draw:shadow(0, 0, 10, 10, 0, { x = 1e3, blur = 8, color = '#000' })",
            false,
        ),
    ] {
        let (theme, _d) = background("reach", "", body);
        let result = run(&theme);
        assert_eq!(result.is_ok(), drawn, "{body}: {result:?}");
        if let Err(failure) = result {
            let why = message(failure);
            assert!(
                why.contains("10^8") || why.contains("4,194,304 at most"),
                "{body}: {why}"
            );
        }
    }
    // A shadow's blur is within the cap with the scales in force: blurred
    // by a million pixels or so (a scale of 10^6 and a blur of 4, on a
    // screen of twice the pixels), the shadow of a 1 × 1 rect crashed the
    // software renderer.
    for (body, drawn) in [
        (
            "draw:push_shadow({ { blur = 100, color = '#000' } }) draw:pop()",
            true,
        ),
        (
            "draw:scale(2) draw:push_shadow({ { blur = 50, color = '#000' } }) draw:pop()",
            true,
        ),
        (
            "draw:scale(1e4) draw:push_shadow({ { blur = 100, color = '#000' } }) draw:pop()",
            false,
        ),
        (
            "draw:scale(1e6) draw:push_shadow({ { x = 2, blur = 4, color = '#000' } }) draw:pop()",
            false,
        ),
        (
            "draw:save() draw:scale(1e6) draw:restore() draw:push_shadow({ { blur = 4, color = '#000' } }) draw:pop()",
            true,
        ),
    ] {
        let (theme, _d) = background("shadow-zoom", "", body);
        let result = run(&theme);
        assert_eq!(result.is_ok(), drawn, "{body}: {result:?}");
        if let Err(failure) = result {
            assert!(
                message(failure).contains("with the scales in force"),
                "{body}"
            );
        }
    }
    // And one more after those three is refused, by itself: a hook that
    // catches the error draws what it drew.
    let (theme, _d) = background(
        "zoom-caught",
        "",
        r##"
        draw:scale(1e7)
        draw:scale(1e7)
        local ok, why = pcall(draw.scale, draw, 1.5)
        assert(not ok and string.find(tostring(why), "draw:scale"), tostring(why))
        draw:rect(0, 0, 1e-7, 1e-7, "#ff0000")
        "##,
    );
    assert_eq!(ops_count(&theme), 3);
}

/// A circle, or a path's rounded corner, of radius 10^7 cost the toolkit
/// a tenth of a second to draw, each (a path may hold 16 384), and so did
/// one of radius 10^6 a million pixels out: the toolkit works its circles
/// and corners out in single precision, to half a unit. Radii are taken up
/// to 10^6, and a circle or a rounded rectangle reaching past 10^5 is
/// given as the cubic curves it is made of, which cost no more out there.
/// (SVG data reaches no further than 10^6: its own test, in `path.rs`.)
/// (Drawn under `scale(0.01)`: on the screen within 10^5 of the window,
/// as 16-G1 hands GTK only what is, and refuses a fill with a curve that
/// reaches past 2^22.)
#[test]
fn circles_and_rounded_corners_far_out_are_drawn_as_curves() {
    let (theme, _d) = background(
        "radius",
        r##"local p = gmnb.path():circle(1, 2, 50):circle(1, 2, 1e7)
            :rounded_rect(0, 0, 4e7, 4e7, { 1e7, 5, 2e6, 0 }):rounded_rect(1, 2, 30, 40, 99)"##,
        r##"
        draw:scale(0.01, 0.01)
        draw:circle(3, 4, 10, "#ffffff")
        draw:circle(3, 4, 1e7, "#ffffff")
        draw:circle(1e6, 0, 1, "#ffffff")
        draw:fill(p, "#ffffff")
        local ok, why = pcall(gmnb.svg_path, "M0 0 A1e12 1e12 0 1 1 10 10 Z")
        assert(not ok and string.find(tostring(why), "past"), tostring(why))
        "##,
    );
    let ops = ops(&theme);
    // About the window: the toolkit's own circle.
    assert!(
        matches!(ops[1], Op::Circle { center: [3.0, 4.0], radius, .. } if radius == 10.0),
        "{:?}",
        ops[1]
    );
    // Far out, or far reaching: curves, the radius taken up to 10^6.
    let curves = |op: &Op| match op {
        Op::Fill { path, .. } => path.segments.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        curves(&ops[2]),
        gmnb_theme::path::circle_curves(3.0, 4.0, 1.0e6)
    );
    assert_eq!(
        curves(&ops[3]),
        gmnb_theme::path::circle_curves(1.0e6, 0.0, 1.0)
    );
    let k = 0.552_284_8f32;
    assert_eq!(
        curves(&ops[3])[..2],
        [
            Segment::MoveTo(1.0e6 + 1.0, 0.0),
            Segment::CurveTo(1.0e6 + 1.0, k, 1.0e6 + k, 1.0, 1.0e6, 1.0),
        ]
    );
    let path = curves(&ops[4]);
    assert_eq!(path[0], Segment::Circle(1.0, 2.0, 50.0));
    assert_eq!(
        path[1..7],
        gmnb_theme::path::circle_curves(1.0, 2.0, 1.0e6)[..]
    );
    // The rounded rectangle, coordinates taken up to 10^7, its corners
    // to 10^6, clockwise from its top left.
    let rounded =
        gmnb_theme::path::rounded_curves(0.0, 0.0, 1.0e7, 1.0e7, &Radius([1.0e6, 5.0, 1.0e6, 0.0]));
    assert_eq!(path[7..17], rounded[..]);
    assert_eq!(rounded[0], Segment::MoveTo(1.0e6, 0.0));
    assert_eq!(rounded[1], Segment::LineTo(1.0e7 - 5.0, 0.0));
    assert_eq!(rounded[3], Segment::LineTo(1.0e7, 1.0e7 - 1.0e6));
    assert_eq!(rounded[5], Segment::LineTo(0.0, 1.0e7));
    assert_eq!(rounded[7], Segment::LineTo(0.0, 1.0e6));
    // A small one stays the toolkit's, its corners as given (the toolkit
    // scales them down to fit).
    assert_eq!(
        path[17],
        Segment::RoundedRect(1.0, 2.0, 30.0, 40.0, Radius([99.0; 4]))
    );
    assert_eq!(path.len(), 18);
    // Corners too large for the rectangle are scaled down together.
    let fitted = gmnb_theme::path::rounded_curves(0.0, 0.0, 10.0, 40.0, &Radius([10.0; 4]));
    assert_eq!(fitted[0], Segment::MoveTo(5.0, 0.0));
    assert_eq!(fitted[1], Segment::LineTo(5.0, 0.0));
    assert_eq!(fitted[3], Segment::LineTo(10.0, 35.0));
}

fn ops_count(theme: &Theme) -> usize {
    ops(theme).len()
}

#[test]
fn the_draw_table_only_works_inside_a_hook_and_cannot_be_changed() {
    let (mut theme, _d) = load(
        "outside",
        r##"
        local kept
        return { api = 1, name = "T",
            style = function(ctx)
                if kept then kept:rect(0, 0, 1, 1, "#fff") end
                return {}
            end,
            layers = { background = { draw = function(draw, frame)
                kept = draw
                local ok = pcall(function() draw.rect = nil end)
                local ok2 = pcall(function() frame.width = 1 end)
                local ok3 = pcall(function() frame.ctx.dark = true end)
                if ok or ok2 or ok3 then error("writable") end
            end } },
        }"##,
    );
    assert!(theme.style(&Ctx::default()).is_ok());
    assert!(run(&theme).is_ok());
    let dark = Ctx {
        dark: true,
        ..Ctx::default()
    };
    let e = theme.style(&dark).unwrap_err().to_string();
    assert!(
        e.contains("can only be called while a draw hook runs"),
        "{e}"
    );
}

// ---- Limits -------------------------------------------------------------------------

/// A frame over `cap` is dropped (also when the hook catches the error),
/// and the hook is switched off after three.
fn dropped(name: &str, top: &str, body: &str, cap: &str) {
    let (theme, _d) = background(name, top, body);
    for round in 1..=3 {
        match run(&theme) {
            Err(Failure::Failed(e)) => {
                let text = e.to_string();
                assert!(text.contains(cap), "{name} round {round}: {text}");
            }
            other => panic!("{name} round {round}: {other:?}"),
        }
    }
    assert_eq!(run(&theme), Err(Failure::Off), "{name}");
    assert!(!theme.draws(LayerKind::Background));
    assert_eq!(theme.hooks(), [("background.draw".to_string(), 3, true)]);

    // Caught by the hook itself, the frame is dropped all the same: the
    // hook returns as if nothing had happened...
    let caught = format!("pcall(function()\n{body}\nend)");
    let (theme, _d) = background(name, top, &caught);
    match run(&theme) {
        Err(Failure::Failed(ThemeError::Limit(text))) => assert!(text.contains(cap), "{text}"),
        other => panic!("{name}, caught: {other:?}"),
    }
    assert_eq!(theme.hooks()[0].1, 1);
    // ... or goes on drawing, and is told again.
    let caught = format!("pcall(function()\n{body}\nend)\ndraw:rect(0, 0, 1, 1, '#fff')");
    let (theme, _d) = background(name, top, &caught);
    match run(&theme) {
        Err(Failure::Failed(e)) => assert!(e.to_string().contains(cap), "{e}"),
        other => panic!("{name}, caught and drawn on: {other:?}"),
    }
}

#[test]
fn a_frame_over_a_cap_is_dropped_and_three_switch_the_hook_off() {
    dropped(
        "segments",
        "local p = gmnb.path() for i = 1, 5000 do p:line_to(i, i) end",
        "for i = 1, 4 do draw:fill(p, '#fff') end",
        "more than 16384 path segments",
    );
    dropped(
        "onepath",
        "local p = gmnb.path() for i = 1, 16385 do p:close() end",
        "draw:stroke(p, 1, '#fff')",
        "more than 16384 path segments",
    );
    dropped(
        "svgsegments",
        "local p = gmnb.svg_path('M0 0' .. string.rep(' 1 1', 900))",
        "for i = 1, 19 do draw:fill(p, '#fff') end",
        "more than 16384 path segments",
    );
    dropped(
        "textbytes",
        "",
        "draw:text(string.rep('x', 257), 0, 0, nil, '#fff')",
        "text of more than 256 bytes",
    );
    dropped(
        "textsize",
        "",
        "draw:text_size(string.rep('x', 257), nil)",
        "text of more than 256 bytes",
    );
    dropped(
        "textcalls",
        "",
        "for i = 1, 33 do draw:text('x', 0, 0, nil, '#fff') draw:text_size('x', nil) end",
        "more than 64 text calls",
    );
    // A shadow table's blur past 100 as written refuses the frame, as in
    // 0.3 (Astra's round-23 sweep review, item 3: the sweep took it as 100,
    // without a word); one of 60 under a scale of 2 is 120 with the scales
    // in force.
    dropped(
        "shadowblur",
        "",
        "draw:shadow(0, 0, 9, 9, 0, { blur = 101, color = '#000' })",
        "draw:shadow: a shadow blurred by more than 100 px",
    );
    dropped(
        "pushshadowblur-written",
        "",
        "draw:push_shadow({ { blur = 2, color = '#000' }, { blur = 400, color = '#000' } })",
        "draw:push_shadow: a shadow blurred by more than 100 px",
    );
    dropped(
        "pushshadowblur",
        "",
        "draw:scale(2, 2) draw:push_shadow({ { blur = 2, color = '#000' }, { blur = 60, color = '#000' } })",
        "a shadow blurred by more than 100 px",
    );
}

/// What a frame costs to draw is capped (docs/theming.md, "Drawing per
/// frame"): each call is charged by what it covers of the layer and its
/// kind, and a 760 × 640 layer's frame has 1000 points, about 100 ms of
/// the software renderer's time or 256 MB of the GL renderer's memory.
/// Within every other cap, 1365 blurs of the whole window took over ten
/// seconds a frame, and 2000 circles over it held 4 GB on GL.
#[test]
fn what_a_frame_costs_to_draw_is_capped() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str, f: &Frame| -> Result<f64, String> {
        let (theme, _d) = background("cost", "", body);
        let result = theme.draw(LayerKind::Background, &Ctx::default(), f);
        match result {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let blurs = |n: u32| {
        format!(
            "for _ = 1, {n} do draw:push_blur(100) draw:rect(0, 0, frame.width, frame.height, '#fff') draw:pop() end"
        )
    };
    // Three blurs of the whole window: drawn, most of what a frame may.
    let three = cost(&blurs(3), &window).unwrap();
    assert!((0.85..1.0).contains(&three), "{three}");
    // A fourth, or the 1365 the other caps let through: the frame is
    // dropped, the error saying why.
    for n in [4, 1365] {
        let e = cost(&blurs(n), &window).unwrap_err();
        assert!(e.contains("what one may to draw"), "{e}");
    }
    // Circles over the whole window (a mask each on GL): 71, not 72.
    let circles = |n: u32| format!("for _ = 1, {n} do draw:circle(380, 320, 600, '#ffffff10') end");
    assert!(cost(&circles(71), &window).is_ok());
    assert!(cost(&circles(72), &window).is_err());
    // Small ones cost what they cover: 2000 of radius 3, a fraction.
    let small = cost(
        "for i = 1, 2000 do draw:circle(i % 700, i % 600, 3, '#ffffff') end",
        &window,
    )
    .unwrap();
    assert!(small < 0.1, "{small}");
    // An effect is charged for what is drawn inside it (a blur's grown by
    // its reach, and the surface it blurs, what is seen of
    // it grown by 1.41 times its radius): blurring a small picture a
    // little is cheap; inside a small clip a large one costs that clip's
    // surface (Astra's eighth review: it was charged as the clip, as
    // cheap). Forty of 100 in a clip of a hundredth of the window took the
    // software renderer 86 ms on the frame-cost probe's faster run (whose
    // blur of 100 over the window took 26 ms, against 42 on the slower,
    // where they would take some 138 ms): at or past a frame's 100.
    let blurred_small = cost(
        "for _ = 1, 40 do draw:push_blur(4) draw:rect(10, 10, 40, 40, '#fff') draw:pop() end",
        &window,
    )
    .unwrap();
    assert!(blurred_small < 0.5, "{blurred_small}");
    let clipped = |n: u32| {
        cost(
            &format!(
                "draw:push_clip(0, 0, 76, 64) for _ = 1, {n} do draw:push_blur(100) draw:rect(0, 0, 760, 640, '#fff') draw:pop() end draw:pop()"
            ),
            &window,
        )
    };
    let four = clipped(4).unwrap();
    assert!(four < 0.3, "{four}");
    assert!(clipped(40).is_err());
    // Through the transforms in force: a tenth of the window scaled by
    // ten is the window, and a blur of 10 there is one of 100 (its cap and
    // its charge are of the layer's pixels: Gemini's fourth review, item 3).
    assert_eq!(
        cost("draw:scale(10) for _ = 1, 3 do draw:push_blur(10) draw:rect(0, 0, 76, 64, '#fff') draw:pop() end", &window)
            .map(|c| (c * 100.0).round()),
        cost(&blurs(3), &window).map(|c| (c * 100.0).round())
    );
    // And a blur scaled down to nothing (in a float) is a layer blurred
    // still: charged as the least blur is, not as none.
    let least = |r: &str| {
        cost(
            &format!(
                "draw:scale(0.1) for _ = 1, 3 do draw:push_blur({r}) draw:rect(0, 0, 7600, 6400, '#fff') draw:pop() end"
            ),
            &window,
        )
        .map(|c| (c * 100.0).round())
    };
    assert_eq!(least("1e-45"), least("1e-30"));
    assert!(least("1e-45").unwrap() > least("0").unwrap());
    assert!(
        cost("draw:scale(10) for _ = 1, 4 do draw:push_blur(100) draw:rect(0, 0, 76, 64, '#fff') draw:pop() end", &window)
            .is_err()
    );
    // What can't be seen costs nothing: off the layer.
    let off = cost(
        "for _ = 1, 100 do draw:push_blur(100) draw:rect(2000, 2000, 760, 640, '#fff') draw:pop() end",
        &window,
    )
    .unwrap();
    assert_eq!(off, 0.0);
    // A gradient costs its kind: twenty radial ones over the window are
    // over (the software renderer's radial gradient is 40 times a colour).
    let radial = |n: u32| {
        format!(
            "local g = gmnb.radial({{ colors = {{ '#ff0000', '#0000ff' }} }}) for _ = 1, {n} do draw:rect(0, 0, frame.width, frame.height, g) end"
        )
    };
    assert!(cost(&radial(18), &window).is_ok());
    assert!(cost(&radial(20), &window).is_err());
    // A layer has as many points for each 760 × 640 of its area, and
    // never fewer than a whole window's: over a quarter of the window,
    // four times as many (a small layer spends little: its sweeps in
    // sweep.rs, at 0 × 0 and 1 × 400, were refused when it had a quarter);
    // over twice the window, as many.
    let quarter = Frame::sized(380.0, 320.0);
    assert!(cost(&radial(72), &quarter).is_ok());
    assert!(cost(&radial(80), &quarter).is_err());
    let double = Frame::sized(1520.0, 640.0);
    assert!(cost(&radial(18), &double).is_ok());
    assert!(cost(&radial(20), &double).is_err());
    // What lies just off the layer is charged when a blur or a shadow
    // brings it into view: blurred, or moved by its offset.
    let off_blur = |n: u32| {
        format!(
            "for _ = 1, {n} do draw:push_blur(100) draw:rect(frame.width + 1, 0, frame.width, frame.height, '#fff') draw:pop() end"
        )
    };
    // (Each blurs a surface of what it brings into view, as far as its
    // blur reaches, grown by that again: 0.4 megapixels.)
    assert!(cost(&off_blur(8), &window).is_ok());
    assert!(cost(&off_blur(1365), &window).is_err());
    let off_shadow = "for _ = 1, 10 do draw:push_shadow({ { x = -1000, blur = 100, color = '#000' } }) draw:rect(frame.width + 1, 0, frame.width, frame.height, '#fff') draw:pop() end";
    assert!(cost(off_shadow, &window).is_err());
    // A blend is charged for all that can be seen, whatever is in it (the
    // software renderer blends whole layers): tiny ones as large ones.
    let tiny_blends = |n: u32| {
        format!(
            "for _ = 1, {n} do draw:push_blend('screen') draw:rect(10, 10, 1, 1, '#fff') draw:pop() draw:rect(10, 10, 1, 1, '#fff') draw:pop() end"
        )
    };
    assert!(cost(&tiny_blends(20), &window).is_ok());
    assert!(cost(&tiny_blends(21), &window).is_err());
    // A picture costs its own pixels however small it is drawn: here a
    // still, 512 x 512, drawn 10 x 10 (a picture's pixels are what the
    // software renderer reads to scale it).
    let small_pictures = |n: u32| {
        format!(
            "local p = gmnb.image('grain512.png') for _ = 1, {n} do draw:image(p, 0, 0, 10, 10) end"
        )
    };
    let each = cost(&small_pictures(1), &window).unwrap();
    assert!((0.02..0.03).contains(&each), "{each}");
    assert!(cost(&small_pictures(1000), &window).is_err());
    // A keypad's or a readout's layer is charged where the window shows
    // what it draws, beyond itself too, and has points for the window it
    // can draw over (here 2320 x 1380, about six and a half windows of
    // 760 x 640): blurs beyond the keypad but in the window cost each the
    // surface they blur, some three windows' worth at 152 points (a tenth
    // of what a frame there may); nine are drawn, ten are not; the same ten
    // off the window cost nothing. (Charged by what they brought into view,
    // at 300, five were drawn and eight were not.)
    let pad = Frame {
        window: Some([-400.0, -300.0, 1920.0, 1080.0]),
        ..Frame::sized(355.0, 355.0)
    };
    let keypad_blurs = |n: u32, x: u32| {
        format!(
            "return {{ api = 1, name = 'T', layers = {{ keypad = {{ draw = function(draw, frame) for _ = 1, {n} do draw:push_blur(100) draw:rect({x}, 0, 700, 700, '#fff') draw:pop() end end }} }} }}"
        )
    };
    for (n, x, drawn) in [(9, 800, true), (10, 800, false), (10, 4000, true)] {
        let (theme, _d) = load("cost-pad", &keypad_blurs(n, x));
        let result = theme.draw(LayerKind::Keypad, &Ctx::default(), &pad);
        assert_eq!(
            result.is_ok(),
            drawn,
            "{n} blurs at {x}: {:?}",
            result.map(|d| d.list.ops.len())
        );
    }
    // A frame that leaves an effect open is charged for it all the same.
    let e = cost(
        "for _ = 1, 3 do draw:push_blur(100) draw:rect(0, 0, frame.width, frame.height, '#fff') draw:pop() end draw:push_blur(100) draw:rect(0, 0, frame.width, frame.height, '#fff')",
        &window,
    )
    .unwrap_err();
    assert!(e.contains("what one may to draw"), "{e}");
}

/// What the window's layers have the renderer hold off-screen is capped,
/// whatever the window's size (docs/theming.md, "What the layers hold
/// off-screen"): the points a frame may spend grow with the window, and 64
/// circles over a window of 3840 × 2160, 0.90 of them, held over 3 GB on GL
/// (a window-sized mask each). The layers on screen share 768 MiB; a frame is
/// told what the others leave it, and the window's scale.
#[test]
fn what_the_layers_hold_off_screen_is_capped_whatever_the_size() {
    const LIMIT: f64 = gmnb_theme::cost::OFFSCREEN_BYTES;
    assert_eq!(LIMIT, 768.0 * 1024.0 * 1024.0);
    // Round 7's hostile theme: 64 circles as large as the window.
    let (circles, _d) = background(
        "offscreen-circles",
        "",
        "for _ = 1, 64 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end",
    );
    let at = |theme: &Theme, w: f32, h: f32, offscreen: f64, density: f32| {
        let f = Frame {
            offscreen,
            density,
            ..Frame::sized(w, h)
        };
        theme
            .draw(LayerKind::Background, &Ctx::default(), &f)
            .map(|_| theme.api().frame_offscreen())
            .map_err(message)
    };
    // At 760 × 640 it holds what was measured (some 250 MB), and is drawn.
    let small = at(&circles, 760.0, 640.0, LIMIT, 1.0).unwrap();
    assert!((2.0e8..3.0e8).contains(&small), "{small}");
    // At 3840 × 2160 it is refused, as past any cap, with its note...
    let e = at(&circles, 3840.0, 2160.0, LIMIT, 1.0).unwrap_err();
    assert!(e.contains("off-screen") && e.contains("805 MB"), "{e}");
    // ...though it costs no more than 0.90 of the frame's points there: the
    // same frame without the limit is drawn, holding 4 GB.
    let unlimited = at(&circles, 3840.0, 2160.0, f64::INFINITY, 1.0).unwrap();
    assert!(unlimited > 4.0e9, "{unlimited}");
    assert!((0.85..0.95).contains(&circles.api().frame_cost()));
    // A window of 1280 × 720 at a scale of 2 has the device pixels of one
    // of 2560 × 1440.
    assert!(at(&circles, 1280.0, 720.0, LIMIT, 1.0).is_ok());
    assert!(at(&circles, 1280.0, 720.0, LIMIT, 2.0).is_err());
    // What the window's other layers leave is what a frame may hold: with
    // 100 MB left, the circles at 760 × 640 are refused too.
    let e = at(&circles, 760.0, 640.0, 1.0e8, 1.0).unwrap_err();
    assert!(e.contains("off-screen") && e.contains("100 MB"), "{e}");
    // The effects hold a surface each, of what is drawn inside them (a
    // blur's grown by its reach) as far as it can be seen; an opacity of
    // 1 and a blur of 0 are drawn straight through.
    let held = |body: &str| {
        let (theme, _d) = background("offscreen-kinds", "", body);
        at(&theme, 760.0, 640.0, LIMIT, 1.0).unwrap()
    };
    let window = 760.0 * 640.0;
    let rect = "draw:rect(0, 0, frame.width, frame.height, '#ffffff80')";
    assert_eq!(held(rect), 0.0);
    assert_eq!(
        held(&format!("draw:push_opacity(0.5) {rect} draw:pop()")),
        7.0 * window
    );
    assert_eq!(
        held(&format!("draw:push_opacity(1) {rect} draw:pop()")),
        0.0
    );
    assert_eq!(held(&format!("draw:push_blur(0) {rect} draw:pop()")), 0.0);
    assert_eq!(
        held(&format!("draw:push_blur(10) {rect} draw:pop()")),
        13.0 * window
    );
    assert_eq!(
        held(&format!(
            "draw:push_mask() {rect} draw:pop() {rect} draw:pop()"
        )),
        14.0 * window
    );
    assert_eq!(
        held(&format!(
            "draw:push_shadow({{ {{ blur = 4, color = '#000' }}, {{ x = 2, color = '#000' }} }}) {rect} draw:pop()"
        )),
        16.0 * window
    );
    // A small group holds little; a clip holds nothing of its own.
    let small_group = held("draw:push_opacity(0.5) draw:rect(10, 10, 76, 64, '#fff') draw:pop()");
    assert_eq!(small_group, 7.0 * 76.0 * 64.0);
    assert_eq!(
        held(&format!(
            "draw:push_clip(0, 0, 760, 640, 40) {rect} draw:pop()"
        )),
        0.0
    );

    // A frosted-glass background (Round 7's, its six panes: five lights as
    // large as the window, blurred behind each pane) holds under three
    // quarters of it at 3840 × 2160 (550 MB), and is drawn at 1920 × 1080
    // and at 3840 × 2160.
    let (glass, _d) = background(
        "offscreen-glass",
        "local ORBS = { { 0.2, 0.25, 0.34, '#ff6a9c' }, { 0.8, 0.2, 0.30, '#5b8cff' }, \
         { 0.55, 0.6, 0.38, '#a46bff' }, { 0.15, 0.85, 0.30, '#2fd6c3' }, { 0.9, 0.9, 0.32, '#ffb454' } }
         local function orbs(draw, w, h)
             local m = math.max(w, h)
             for _, o in ORBS do
                 local cx, cy = o[1] * w, o[2] * h
                 draw:circle(cx, cy, o[3] * m, gmnb.radial({ center = { cx, cy }, radius = o[3] * m,
                     colors = { gmnb.alpha(o[4], 0.85), gmnb.alpha(o[4], 0) } }))
             end
         end
         local function pane(draw, x, y, w, h, r, W, H)
             draw:shadow(x, y + 10, w, h, r, { x = 0, y = 12, blur = 40, spread = -6, color = gmnb.alpha('#000000', 0.45) })
             draw:push_clip(x, y, w, h, r)
             draw:push_blur(28)
             orbs(draw, W, H)
             draw:pop()
             draw:rect(x, y, w, h, gmnb.alpha('#ffffff', 0.07))
             draw:pop()
             draw:border(x, y, w, h, r, 1, gmnb.alpha('#ffffff', 0.28))
         end",
        "local w, h = frame.width, frame.height
         draw:rect(0, 0, w, h, gmnb.linear({ angle = 160, colors = { '#12172b', '#1b1038' } }))
         orbs(draw, w, h)
         pane(draw, 12, 12, w - 24, h * 0.22, 18, w, h)
         pane(draw, 12, h * 0.3, w - 24, h * 0.68, 18, w, h)
         for i = 3, 6 do
             pane(draw, w * (0.1 + 0.1 * i), h * 0.1 * i, w * 0.25, h * 0.2, 14, w, h)
         end",
    );
    let hd = at(&glass, 1920.0, 1080.0, LIMIT, 1.0).unwrap();
    let uhd = at(&glass, 3840.0, 2160.0, LIMIT, 1.0).unwrap();
    assert!(hd < uhd && uhd < 0.75 * LIMIT, "{hd} {uhd}");

    // A preview tile is no layer of the window's, and has no allowance of
    // its own (the owner's decision, round 23): what it holds is counted, and
    // Settings' tiles share one pool, past which a tile shows a plain
    // stand-in (the app's `layers::tile`). Tile-sized circles, as many as a
    // tile's points buy, are drawn and counted; a blur and a mask over it all
    // too.
    let tile = |body: &str| {
        let (theme, _d) = load(
            "offscreen-tile",
            &format!(
                "return {{ api = 1, name = 'T', options = {{
                    {{ id = 'p', type = 'choice', choices = {{ {{ id = 'a' }} }},
                      preview = function(draw, frame, choice)
                          local w, h = frame.width, frame.height
                          {body}
                      end }} }} }}"
            ),
        );
        let result = theme.preview(&theme.def.options[0], "a", &Ctx::default());
        result
            .map(|_| theme.api().frame_offscreen())
            .map_err(|e| e.to_string())
    };
    let circles = tile("for i = 1, 25 do draw:circle(w / 2, h / 2, w, '#336699') end").unwrap();
    // Each circle's whole mask, 192 px across, as GL keeps it (4 × 195²
    // bytes), more than the 43,008 bytes of the tile it covers.
    assert!(
        (circles - 25.0 * 152_100.0).abs() < 1.0,
        "25 tile-sized circles, each 152,100 bytes: {circles}"
    );
    let glassy = tile(
        "draw:push_blur(8) draw:circle(w / 2, h / 2, w, '#336699') draw:pop() \
         draw:push_mask() draw:rect(0, 0, w, h, '#fff') draw:pop() draw:rect(0, 0, w, h, '#f00') draw:pop()",
    )
    .unwrap();
    // (Within three tenths of it: the circle's mask is held as far as
    // the blur reaches beyond the tile, which it blurs onto it.)
    assert!(glassy > 0.0 && glassy < 0.3 * 1024.0 * 1024.0, "{glassy}");
}

/// A path that crosses itself is charged by its crossings (R5-D-2): the
/// toolkit's tessellator spends time on each, and a polygon of 8000 corners
/// that all cross is 16 million of them, 12 s of the software renderer to
/// stroke it and 1.5 s to fill it (16 000 corners: two minutes, 3 s), at
/// 1.3% of what a frame may cost by the area alone.
#[test]
fn a_path_that_crosses_itself_is_charged_by_its_crossings() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("crossings", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    // A star: each corner joined to the one almost opposite, so each line
    // crosses nearly all the others.
    let star = |n: u32, call: &str| {
        format!(
            "local n = {n} local p = gmnb.path() local k = n // 2 - 1 \
             for i = 0, n - 1 do local a = (i * k % n) / n * 2 * math.pi \
                 local x, y = 300 + 280 * math.cos(a), 300 + 280 * math.sin(a) \
                 if i == 0 then p:move_to(x, y) else p:line_to(x, y) end end \
             p:close() {call}"
        )
    };
    let stroke = "draw:stroke(p, 1, '#ff000080')";
    let fill = "draw:fill(p, '#ff000080', 'even-odd')";
    assert!(cost(&star(400, stroke)).is_ok());
    over(cost(&star(1000, stroke)).unwrap_err());
    over(cost(&star(16000, stroke)).unwrap_err());
    assert!(cost(&star(1000, fill)).is_ok());
    over(cost(&star(2400, fill)).unwrap_err());
    over(cost(&star(16000, fill)).unwrap_err());
    // ... through a curve's control points, and SVG data.
    over(
        cost(
            "local p = gmnb.path() for i = 0, 3000 do p:move_to(0, 0) p:curve_to(700, i % 600, 0, i % 500, 700, 600 - i % 600) end \
             draw:stroke(p, 1, '#fff')",
        )
        .unwrap_err(),
    );
    over(
        cost(
            "local d = {'M0 0'} for i = 0, 2000 do d[#d + 1] = ('L%d %d'):format((i * 337) % 700, (i % 2) * 600) end \
             draw:stroke(gmnb.svg_path(table.concat(d, ' ')), 1, '#fff')",
        )
        .unwrap_err(),
    );
    // ... and lines that cross nowhere but lie across each other: a fan of
    // thick lines from one point (8000 of them took the software renderer
    // 1.9 s), arches of one span with short lines through their crowns,
    // which cross the curves where the control points joined don't (3000
    // of each took it 3.2 s), concentric circles with radial lines.
    over(
        cost(
            "local n = 1000 local p = gmnb.path() for i = 0, n - 1 do local a = i / n * 2 * math.pi \
                 p:move_to(300, 300) p:line_to(300 + 280 * math.cos(a), 300 + 280 * math.sin(a)) end \
             draw:stroke(p, 2, '#ff000080')",
        )
        .unwrap_err(),
    );
    over(
        cost(
            "local n = 3000 local p = gmnb.path() \
             for i = 0, n - 1 do p:move_to(100, 400) p:quad_to(300, i * 0.01, 500, 400) end \
             for i = 0, n - 1 do local x = 290 + (i / n) * 20 p:move_to(x, 195) p:line_to(x + 0.01, 225) end \
             draw:stroke(p, 1, '#ff000080')",
        )
        .unwrap_err(),
    );
    over(
        cost(
            "local n = 3000 local p = gmnb.path() for i = 1, n do p:circle(300, 300, i * 280 / n) end \
             for i = 0, n - 1 do local a = i / n * 2 * math.pi \
                 p:move_to(300 + 10 * math.cos(a), 300 + 10 * math.sin(a)) p:line_to(300 + 270 * math.cos(a), 300 + 270 * math.sin(a)) end \
             draw:stroke(p, 1, '#ff000080')",
        )
        .unwrap_err(),
    );
    // What doesn't cross is as before, however many lines: a sine of 16 000,
    // a regular polygon of 5000 corners, a thousand parallel lines, scanlines, a sunburst of 300 rays.
    for body in [
        "local p = gmnb.path():move_to(0, 300) for i = 1, 16000 do p:line_to(i * 0.045, 300 + 100 * math.sin(i * 0.01)) end draw:stroke(p, 2, '#fff')",
        "local p = gmnb.path():move_to(500, 300) for i = 1, 5000 do local a = i / 5000 * 2 * math.pi p:line_to(300 + 200 * math.cos(a), 300 + 200 * math.sin(a)) end p:close() draw:fill(p, '#fff') draw:stroke(p, 2, '#000')",
        "local p = gmnb.path() for i = 1, 1000 do p:move_to(0, i * 0.5) p:line_to(700, i * 0.5 + 100) end draw:stroke(p, 1, '#fff')",
        "local n = 300 local p = gmnb.path() for i = 0, n - 1 do local a = i / n * 2 * math.pi p:move_to(300, 300) p:line_to(300 + 280 * math.cos(a), 300 + 280 * math.sin(a)) end draw:stroke(p, 2, '#fff')",
        "local p = gmnb.path() for i = 1, 2160 do p:move_to(0, i * 0.3) p:line_to(700, i * 0.3) end draw:stroke(p, 0.25, '#fff')",
    ] {
        let c = cost(body).unwrap();
        assert!(c < 0.5, "{body}: {c}");
    }
}

/// R6-A-1: a circle or a rounded rectangle far from the origin is made of
/// curves, and was counted as one segment: 16 384 of them were 200 000
/// lines, and the path's crossings are counted over the first 70 000 and no
/// further. A star of 2400 corners stroked behind 5400 far circles (of no
/// size: they cost the hook nothing) was charged nothing for its crossings
/// and took the software renderer 0.85 s of the main thread, 8 times what
/// a frame may; alone, it is refused.
#[test]
fn far_shapes_count_as_the_curves_they_are_made_of() {
    let window = Frame::sized(760.0, 640.0);
    let body = |far: u32, shape: &str| {
        format!(
            "local p = gmnb.path() \
             for i = 0, {far} do p:{shape} end \
             local n = 2400 local k = n // 2 - 1 \
             for i = 0, n - 1 do local a = (i * k % n) / n * 2 * math.pi \
                 local x, y = 300 + 280 * math.cos(a), 300 + 280 * math.sin(a) \
                 if i == 0 then p:move_to(x, y) else p:line_to(x, y) end end \
             p:close() draw:stroke(p, 1, '#ff000080')"
        )
    };
    let draw = |far: u32, shape: &str| {
        let (theme, _d) = background("far", "", &body(far, shape));
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    // The star alone is over (its crossings are counted).
    let alone = draw(0, "move_to(0, 0)").unwrap_err();
    assert!(alone.contains("what one may to draw"), "{alone}");
    for shape in [
        "circle(2e5, 2e5, 0)",
        "rounded_rect(2e5, 2e5, 0, 0, 0)",
        "circle(2e5 + i * 1000, 2e5, 10)",
    ] {
        let e = match draw(5400, shape) {
            Ok(c) => panic!("{shape}: drawn, at {c}"),
            Err(e) => e,
        };
        assert!(
            e.contains("path segments") || e.contains("what one may to draw"),
            "{shape}: {e}"
        );
    }
}

/// A dashed stroke is charged by its dashes (R5-D-1): the toolkit's stroker
/// makes a shape of each, and a zigzag of 2000 lines dashed 0.5 on, 0.5 off
/// was 14 million of them, a minute of the main thread (the software
/// renderer; round caps, gigabytes) in a frame that covered a window's
/// worth, which the area charge alone let through.
/// A linear gradient across the axes is charged as one whatever says so:
/// its angle, its two points placed corner to corner, or a turn in force
/// (the toolkit draws the three alike; the probe: 2 stops over the window,
/// 6.5 ms across the axes against 0.08 along them, opaque). Round 8, A.
#[test]
fn a_gradient_across_the_axes_is_charged_as_one_however_it_is_placed() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> f64 {
        let (theme, _d) = background("across", "", body);
        theme
            .draw(LayerKind::Background, &Ctx::default(), &window)
            .map(|_| theme.api().frame_cost())
            .unwrap_or_else(|e| panic!("{body}: {}", message(e)))
    };
    let rect = |paint: &str| format!("draw:rect(0, 0, frame.width, frame.height, {paint})");
    let colors = "colors = { '#000000', '#ffffff' }";
    let along = cost(&rect(&format!("gmnb.linear({{ angle = 90, {colors} }})")));
    let angled = cost(&rect(&format!("gmnb.linear({{ angle = 30, {colors} }})")));
    let placed = cost(&rect(&format!(
        "gmnb.linear({{ from = {{ 0, 0 }}, to = {{ frame.width, frame.height }}, {colors} }})"
    )));
    let level = cost(&rect(&format!(
        "gmnb.linear({{ from = {{ 0, 0 }}, to = {{ frame.width, 0 }}, {colors} }})"
    )));
    let turned = cost(&format!(
        "draw:rotate(30) {}",
        rect(&format!("gmnb.linear({{ angle = 90, {colors} }})"))
    ));
    assert!(angled > 10.0 * along, "{angled} {along}");
    assert!(
        placed >= angled * 0.99,
        "placed corner to corner: {placed} against {angled}"
    );
    assert!(level < 2.0 * along, "placed level: {level} against {along}");
    assert!(
        turned >= angled * 0.5,
        "under a turn: {turned} against {angled}"
    );
}

#[test]
fn a_dashed_stroke_is_charged_by_its_dashes() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("dashes", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    let zigzag = |lines: u32, stroke: &str| {
        format!(
            "local p = gmnb.path():move_to(0, 100) \
             for i = 1, {lines} do p:line_to(i % 2 == 0 and 0 or 700, 100 + (i % 7) * 40) end \
             draw:stroke(p, {stroke}, '#ff0000')"
        )
    };
    // The hostile frames: butt caps, round caps, an odd list (gone through
    // twice), and a long line, mostly beyond the layer.
    for stroke in [
        "{ width = 2, dash = { 0.5, 0.5 } }",
        "{ width = 2, cap = 'round', join = 'round', dash = { 0.5, 0.5 } }",
        "{ width = 2, dash = { 0.5 } }",
        "{ width = 2, dash = { 0, 0.001 } }",
    ] {
        over(cost(&zigzag(2000, stroke)).unwrap_err());
    }
    over(
        cost("draw:stroke(gmnb.path():move_to(0, 0):line_to(1e6, 0), { width = 1, dash = { 1, 1 } }, '#fff')")
            .unwrap_err(),
    );
    // Many strokes, each fewer dashes than a frame has: together over.
    over(
        cost("for i = 1, 100 do draw:stroke(gmnb.path():move_to(0, i):line_to(700, i), { width = 1, dash = { 0.2, 0.2 } }, '#fff') end")
            .unwrap_err(),
    );
    // SVG data, a rectangle, a circle, a curve: counted as long as they are.
    for path in [
        "gmnb.svg_path('M0 0 L9e5 0')",
        "gmnb.svg_path('M0 0 C 0 9e5 9e5 9e5 9e5 0')",
        "gmnb.svg_path('M0 0 A 4e5 4e5 0 1 1 1 1')",
        "gmnb.path():rect(0, 0, 3e5, 3e5)",
        "gmnb.path():circle(0, 0, 1e6)",
        "gmnb.path():move_to(0, 0):line_to(1e6, 0):close()",
    ] {
        over(
            cost(&format!(
                "draw:stroke({path}, {{ width = 1, dash = {{ 1, 1 }} }}, '#fff')"
            ))
            .unwrap_err(),
        );
    }
    // What themes use is cheap: a dashed rectangle (Layer tests use one),
    // a long dashed line, a dotted circle.
    for body in [
        "draw:stroke(gmnb.path():rounded_rect(4.5, 4.5, 60, 40, 3), { width = 1, dash = { 3, 2 } }, '#fff')",
        "draw:stroke(gmnb.path():move_to(0, 0):line_to(2000, 0), { width = 2, dash = { 4, 4 } }, '#fff')",
        "draw:stroke(gmnb.path():circle(300, 300, 200), { width = 2, cap = 'round', dash = { 0, 8 } }, '#fff')",
    ] {
        let c = cost(body).unwrap();
        assert!(c < 0.2, "{body}: {c}");
    }
    // 60 000 butt-capped dashes are drawn (66 000 are what a 760 x 640
    // frame has points for); 80 000 are not.
    let line = |dashes: u32| {
        format!(
            "draw:stroke(gmnb.path():move_to(0, 0):line_to({}, 0), {{ width = 1, dash = {{ 1, 1 }} }}, '#fff')",
            dashes * 2
        )
    };
    assert!(cost(&line(60_000)).is_ok());
    over(cost(&line(80_000)).unwrap_err());
}

/// R7-D-1: a dashed stroke was charged 0.2 points a dash whatever it was,
/// 5000 dashes to a 760 x 640 frame: a dot grid (a dot every 8 px, 7600
/// dashes), a dotted graph paper (a line every 8 px, dashed 1 on, 2 off:
/// 40 000) and a field of round dots were all refused. Measured on the
/// software renderer (processor time, the app at 760 x 640 and 1920 x 1080)
/// a butt-capped dash costs 0.13 to 0.26 us, however many cross (the dotted
/// graph paper's 40 000: 5 ms of a frame, charged 650 ms), and a round-capped
/// one 1.3 to 2 us (7600: 13 ms; 83 000: 105 ms). The weights keep a frame
/// of them inside its allowance, a frame has at most 262 144 units of them
/// at the cheap weight in a window of any size (a butt cap is one unit,
/// another cap three), and the hostile frames of R5-D-1 are as refused as
/// before.
#[test]
fn dashed_grids_and_dotted_papers_are_drawn() {
    let cost = |w: f32, h: f32, body: &str| -> Result<f64, String> {
        let (theme, _d) = background("dotgrid", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(w, h)) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    // A dot every `gap` px, a dashed line for each row of them.
    let dots = |gap: u32, cap: &str, w: u32, h: u32| {
        format!(
            "local p = gmnb.path() for y = {gap}, {h}, {gap} do p:move_to(0, y):line_to({w}, y) end \
             draw:stroke(p, {{ width = 2, cap = '{cap}', dash = {{ 0.01, {gap} }} }}, '#888')"
        )
    };
    // 760 x 640: 7600 round dots (a dot every 8 px) and 19 000 butt dashes (a
    // dot every 5 px) are drawn.
    assert!(cost(760.0, 640.0, &dots(8, "round", 760, 640)).unwrap() < 0.9);
    assert!(cost(760.0, 640.0, &dots(5, "butt", 760, 640)).unwrap() < 0.4);
    // 1920 x 1080: a round dot every 8 px (32 000) too.
    assert!(cost(1920.0, 1080.0, &dots(8, "round", 1920, 1080)).unwrap() < 0.9);
    // A graph paper in one path, its fine lines (a horizontal and a vertical
    // for every 8 px) dotted 1 on, 2 off: 40 000 dashes crossing each other.
    let paper = "local p = gmnb.path() \
        for x = 0, 760, 8 do p:move_to(x + 0.5, 0):line_to(x + 0.5, 640) end \
        for y = 0, 640, 8 do p:move_to(0, y + 0.5):line_to(760, y + 0.5) end \
        draw:stroke(p, { width = 1, dash = { 1, 2 } }, '#3aa0a0')";
    assert!(cost(760.0, 640.0, paper).unwrap() < 0.9);
    // Still refused: round dots every 3 px, and what no window has room for,
    // in the largest: 1 120 000 dashes of an 800-line zigzag, 1 400 000 round
    // ones in parallel (R5-D-1).
    over(cost(760.0, 640.0, &dots(3, "round", 760, 640)).unwrap_err());
    let zigzag = "local p = gmnb.path():move_to(0, 100) \
        for i = 1, 800 do p:line_to(i % 2 == 0 and 0 or 7600, 100 + (i % 7) * 400) end \
        draw:stroke(p, { width = 2, dash = { 0.5, 0.5 } }, '#f00')";
    over(cost(7680.0, 4320.0, zigzag).unwrap_err());
    over(cost(7680.0, 4320.0, &dots(1, "round", 7680, 4320)).unwrap_err());
    // The units are a frame's, not a window's: 20 000 px of dashes 0.01 on,
    // 0.01 off are a million, which 8K, where 1000 points make 68 000, does
    // not draw.
    over(
        cost(
            7680.0,
            4320.0,
            "draw:stroke(gmnb.path():move_to(0, 0):line_to(20000, 0), { width = 1, dash = { 0.01, 0.01 } }, '#fff')",
        )
        .unwrap_err(),
    );
}

/// R7-D-2: a round-capped dash costs the software renderer the more the
/// wider its stroke is, its disc being that wide: 4560 dashes (12 lines of
/// 380) of a stroke 1.5 px wide took 27 ms of a 760 x 640 frame, 20 px 130
/// ms, 100 px 1 s and 600 px 5 s (on the first weights, 1.3 s at 600 px of
/// 4560, which they charged 93% of a frame's 100 ms). A butt cap costs no
/// more wide.
#[test]
fn wide_round_dashes_are_charged_by_their_width() {
    let cost = |w: f32, h: f32, body: &str| -> Result<f64, String> {
        let (theme, _d) = background("widedash", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(w, h)) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    let wide = |cap: &str, width: u32| {
        format!(
            "local p = gmnb.path() for y = 30, 580, 50 do p:move_to(0, y):line_to(760, y) end \
             draw:stroke(p, {{ width = {width}, cap = '{cap}', dash = {{ 1, 1 }} }}, '#888')"
        )
    };
    over(cost(760.0, 640.0, &wide("round", 600)).unwrap_err());
    over(cost(760.0, 640.0, &wide("round", 100)).unwrap_err());
    over(cost(760.0, 640.0, &wide("square", 600)).unwrap_err());
    assert!(cost(760.0, 640.0, &wide("butt", 600)).unwrap() < 0.9);
    assert!(cost(760.0, 640.0, &wide("round", 6)).unwrap() < 0.9);
}

#[test]
fn frames_at_the_caps_are_drawn() {
    let (theme, _d) = background(
        "atcaps",
        "local p = gmnb.path() for i = 1, 16384 do p:close() end",
        r##"
        draw:fill(p, "#fff")
        for i = 1, 32 do draw:push_opacity(0.9) end
        for i = 1, 32 do draw:pop() end
        for i = 1, 32 do draw:save() end
        for i = 1, 32 do draw:restore() end
        for i = 1, 64 do draw:text(string.rep("x", 256), 0, 0, nil, "#fff") end
        draw:push_blur(100)
        draw:pop()
        for i = 1, 4096 - 195 do draw:rect(0, 0, 1, 1, "#fff") end
        "##,
    );
    assert_eq!(ops(&theme).len(), 4096);
}

#[test]
fn what_is_left_open_is_closed_and_reported_once() {
    let (theme, _d) = background(
        "open",
        "",
        "draw:save() draw:push_opacity(0.5) draw:push_mask() draw:rect(0, 0, 1, 1, '#fff')",
    );
    let list = ops(&theme);
    assert_eq!(
        list[4..],
        [Op::Pop, Op::Pop, Op::Pop, Op::Restore],
        "{list:?}"
    );
    assert!(theme.api().was_unbalanced());
    let notes = theme.take_draw_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0]
            .message
            .contains("3 pushes and 1 saves were left open")
    );
    // The next frame is closed too, and says nothing more.
    assert_eq!(ops(&theme).len(), 8);
    assert!(theme.take_draw_notes().is_empty());
}

#[test]
fn a_hook_that_fails_or_runs_out_of_time_draws_nothing_and_strikes() {
    let (theme, _d) = background("fails", "", "draw:rect(0, 0, 1, 1, '#fff') error('no')");
    for _ in 0..3 {
        assert!(matches!(
            run(&theme),
            Err(Failure::Failed(ThemeError::Runtime { .. }))
        ));
    }
    assert_eq!(run(&theme), Err(Failure::Off));

    let d = dir("slow");
    let limits = Limits {
        frame: Duration::from_millis(20),
        ..patient()
    };
    let theme = load_in(
        &d,
        "return { api = 1, name = 'T', layers = { background = { draw = function(draw) while true do end end } } }",
        limits,
    );
    for _ in 0..3 {
        assert!(matches!(
            run(&theme),
            Err(Failure::Failed(ThemeError::Timeout(_)))
        ));
    }
    assert_eq!(run(&theme), Err(Failure::Off));

    // A theme without the layer, or without a draw hook in it.
    let (theme, _d) = load(
        "nolayer",
        "return { api = 1, name = 'T', layers = { keypad = {} } }",
    );
    assert_eq!(run(&theme), Err(Failure::Off));
    assert_eq!(
        theme.draw(LayerKind::Keypad, &Ctx::default(), &frame()),
        Err(Failure::Off)
    );
    assert!(theme.hooks().is_empty());
}

#[test]
fn the_heap_cap_holds_through_the_librarys_functions() {
    // The library's functions build their values with the cap lifted (a
    // speed-up). A theme that keeps what they return in a table it made
    // beforehand allocates nothing itself: the cap must stop it all the
    // same, and stopping it unloads the theme.
    let cap = 2 << 20;
    let limits = Limits {
        memory: cap,
        ..patient()
    };
    let d = dir("heapcap");
    let theme = load_in(
        &d,
        r##"
        local kept = table.create(40000)
        local sixteen = {}
        for i = 1, 16 do sixteen[i] = "#ff8800" end
        local spec = { colors = sixteen }
        return { api = 1, name = "T", layers = { background = { draw = function(draw, frame)
            for i = 1, #kept == 0 and 40000 or 0 do
                kept[i] = gmnb.linear(spec)
            end
        end } } }
        "##,
        limits,
    );
    assert!(matches!(
        run(&theme),
        Err(Failure::Failed(ThemeError::Memory(_)))
    ));
    assert!(theme.is_dead());
    // Over by no more than the one value the last call built.
    let used = theme.engine().used_memory();
    assert!(
        used <= cap + (64 << 10),
        "{used} bytes in a heap capped at {cap}"
    );
    // Caught by the theme, it is still stopped: nothing more can be made.
    let d = dir("heapcap-caught");
    let theme = load_in(
        &d,
        r##"
        local kept = table.create(40000)
        local spec = { colors = { "#ff8800", "#0088ff", "#ff8800", "#0088ff", "#ff8800", "#0088ff", "#ff8800", "#0088ff" } }
        local made = 0
        return { api = 1, name = "T", layers = { background = { draw = function(draw, frame)
            for i = 1, 40000 do
                local ok, g = pcall(gmnb.linear, spec)
                if not ok then break end
                made += 1
                kept[made] = g
            end
            draw:rect(0, 0, made, 1, "#ffffff")
        end } } }
        "##,
        Limits {
            memory: cap,
            ..patient()
        },
    );
    let _ = run(&theme);
    let used = theme.engine().used_memory();
    assert!(
        used <= cap + (64 << 10),
        "{used} bytes in a heap capped at {cap}"
    );
}

// ---- Determinism ----------------------------------------------------------------------

#[test]
fn the_same_frame_draws_the_same_list() {
    let body = r##"
        local w, h = frame.width, frame.height
        for i = 1, 20 do
            local t = frame.time * 0.3 + i
            draw:circle(w * (0.5 + 0.4 * math.sin(t)), h * (0.5 + 0.4 * math.cos(t * 1.3)), 10 + i,
                gmnb.radial({ center = { w / 2, h / 2 }, radius = 40 + i,
                    colors = { gmnb.hsl(i * 18, 0.8, 0.6), gmnb.alpha("#ffffff", 0) } }))
        end
        draw:fill(gmnb.path():move_to(0, 0):line_to(w, h * math.sin(frame.time)):close(), "#00000040")
        return 0
    "##;
    let (a, _da) = background("same-a", "", body);
    let (b, _db) = background("same-b", "", body);
    let mut f = frame();
    for step in 0..5 {
        f.time = step as f64 * 0.37;
        let first = a.draw(LayerKind::Background, &Ctx::default(), &f).unwrap();
        let again = a.draw(LayerKind::Background, &Ctx::default(), &f).unwrap();
        let other = b.draw(LayerKind::Background, &Ctx::default(), &f).unwrap();
        assert_eq!(first, again);
        assert_eq!(first, other);
        assert_eq!(first.list.ops.len(), 21);
    }
}

// ---- Paths ------------------------------------------------------------------------------

#[test]
fn a_path_is_read_as_it_is_when_it_is_drawn() {
    let (theme, _d) = background(
        "paths",
        "local kept = gmnb.path():move_to(1, 1)",
        r##"
        draw:fill(kept, "#fff")
        kept:line_to(2, 2)
        draw:fill(kept, "#fff")
        -- An SVG path can be added to like any other.
        draw:fill(gmnb.svg_path("M0 0L4 4"):close(), "#fff")
        "##,
    );
    let ops = ops(&theme);
    let segments = |i: usize| match &ops[i] {
        Op::Fill { path, .. } => path.segments.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(segments(0), [Segment::MoveTo(1.0, 1.0)]);
    assert_eq!(
        segments(1),
        [Segment::MoveTo(1.0, 1.0), Segment::LineTo(2.0, 2.0)]
    );
    assert_eq!(
        segments(2),
        [Segment::Svg(Rc::from("M0 0L4 4")), Segment::Close]
    );
}

// ---- Pictures -----------------------------------------------------------------------------

/// A PNG's first bytes for a picture of this size (no pixels: only the
/// header is looked at when a theme asks for it).
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    out.extend(width.to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out
}

fn jpeg_header(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8];
    out.extend(height.to_be_bytes());
    out.extend(width.to_be_bytes());
    out.extend([3, 0, 0, 0]);
    out
}

#[test]
fn images_come_from_the_themes_folder_within_their_caps() {
    assert_eq!(
        gmnb_theme::picture::image_size(&png_header(640, 480)),
        Some((640, 480))
    );
    assert_eq!(
        gmnb_theme::picture::image_size(&jpeg_header(300, 200)),
        Some((300, 200))
    );
    // A header cut short has no size.
    assert_eq!(gmnb_theme::picture::image_size(b"GIF89a"), None);
    assert_eq!(
        gmnb_theme::picture::image_size(b"GIF89a\x40\x01\xf0\x00\x00\x00\x00"),
        Some((320, 240))
    );

    let d = dir("images");
    let images = d.0.join("images");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("a.png"), png_header(64, 32)).unwrap();
    std::fs::write(images.join("b.jpg"), jpeg_header(300, 200)).unwrap();
    std::fs::write(images.join("wide.png"), png_header(16_385, 10)).unwrap();
    std::fs::write(images.join("text.png"), b"not a picture").unwrap();
    let mut heavy = png_header(8, 8);
    heavy.resize((32 << 20) + 1, 0);
    std::fs::write(images.join("heavy.png"), heavy).unwrap();
    std::fs::write(d.0.join("outside.png"), png_header(4, 4)).unwrap();
    let theme = load_in(
        &d,
        r##"
        local a = gmnb.image("images/a.png")
        assert(a.width == 64 and a.height == 32 and a == gmnb.image("images/a.png"))
        local b = gmnb.image("images/b.jpg")
        assert(b.width == 300 and b.height == 200)
        for _, file in { "images/wide.png", "images/text.png", "images/heavy.png", "images/none.png",
            "../outside.png", "/etc/passwd", "images/../../x.png" } do
            local p = gmnb.image(file)
            assert(p.width == 0 and p.height == 0, file)
        end
        return { api = 1, name = "T", layers = { background = { draw = function(draw)
            draw:image(a, 0, 0, 64, 32)
            draw:image(gmnb.image("images/none.png"), 0, 0, 1, 1)
        end } } }
        "##,
        patient(),
    );
    assert_eq!(theme.api().pictures().len(), 2);
    assert_eq!(ops(&theme).len(), 1);
    let notes: Vec<String> = theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect();
    for part in [
        "wide.png is 16385×10",
        "text.png is not a PNG, JPEG, WebP or GIF picture",
        "heavy.png is 33554433 bytes",
        "none.png",
        "outside.png",
        "/etc/passwd",
    ] {
        assert!(notes.iter().any(|n| n.contains(part)), "{part}: {notes:?}");
    }
    // Asked for again every frame, a missing picture is noted once.
    assert_eq!(notes.iter().filter(|n| n.contains("none.png")).count(), 1);

    // These files are headers and nothing more: enough for a theme to be
    // told a size, and no picture. When the app comes to draw one it has
    // no pixels: it keeps its size, draws nothing, and the author is told
    // once. It is not decoded twice.
    assert!(theme.api().pictures().pixels(ImageId(0)).is_none());
    assert!(theme.api().still(ImageId(0)).is_none());
    assert!(theme.api().still(ImageId(0)).is_none());
    assert_eq!(
        theme
            .api()
            .pictures()
            .get(ImageId(0))
            .map(|p| (p.width, p.height)),
        Some((64, 32))
    );
    let notes = theme.take_draw_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].message.contains("a.png can't be decoded")
            && notes[0].message.contains("it draws nothing"),
        "{notes:?}"
    );

    // Any number of images (0.3: sixteen), and 32 MiB decoded in all.
    let d = dir("manyimages");
    for i in 1..=17 {
        std::fs::write(d.0.join(format!("{i}.png")), png_header(16, 16)).unwrap();
    }
    for i in 1..=3 {
        std::fs::write(d.0.join(format!("big{i}.png")), png_header(2048, 2048)).unwrap();
    }
    let theme = load_in(
        &d,
        r##"
        for i = 1, 17 do assert(gmnb.image(i .. ".png").width == 16) end
        return { api = 1, name = "T" }
        "##,
        patient(),
    );
    assert_eq!(theme.api().pictures().len(), 17);
    let notes = theme.take_draw_notes();
    assert!(notes.is_empty(), "{notes:?}");
    let theme = load_in(
        &d,
        r##"
        assert(gmnb.image("big1.png").width == 2048 and gmnb.image("big2.png").width == 2048)
        assert(gmnb.image("big3.png").width == 0)
        return { api = 1, name = "T" }
        "##,
        patient(),
    );
    let notes = theme.take_draw_notes();
    assert!(
        notes[0].message.contains("over 32 MiB decoded"),
        "{notes:?}"
    );
}

// ---- Text ------------------------------------------------------------------------------------

struct Fixed;

impl TextMeasure for Fixed {
    fn measure(&self, text: &str, font: &Font) -> (f32, f32) {
        (text.len() as f32 * 10.0, font.size + font.weight / 100.0)
    }
}

#[test]
fn text_is_measured_by_the_app_and_fonts_lie_on_the_body_text() {
    let (mut theme, _d) = load(
        "text",
        r##"
        return { api = 1, name = "T",
            style = function() return { fonts = { ui = "Serif" }, text = { body = { size = 17, weight = 450 } } } end,
            layers = { background = { draw = function(draw)
                local w, h = draw:text_size("abc", { size = 30 })
                draw:rect(0, 0, w, h, "#fff")
                draw:text("abc", 0, 0, { weight = 700, bogus = 1 }, "#fff")
                draw:text("abc", 0, 0, nil, "#fff")
            end } },
        }"##,
    );
    // Without a measurer: half an em a character, 1.2 em a line.
    let ops = ops(&theme);
    assert!(matches!(ops[0], Op::Rect { rect, .. } if rect == [0.0, 0.0, 45.0, 36.0]));
    theme.api().set_measure(Rc::new(Fixed));
    theme.style(&Ctx::default()).unwrap();
    let ops = ops_of(&theme);
    // Measured in the font given, laid onto the style's body text.
    assert!(
        matches!(ops[0], Op::Rect { rect, .. } if rect == [0.0, 0.0, 30.0, 34.5]),
        "{:?}",
        ops[0]
    );
    let font = |i: usize| match &ops[i] {
        Op::Text { font, .. } => font.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (font(1).family.clone(), font(1).size, font(1).weight),
        (vec!["Serif".to_string()], 17.0, 700.0)
    );
    assert_eq!((font(2).size, font(2).weight), (17.0, 450.0));
    let notes = theme.take_draw_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].message.contains("font.bogus"), "{notes:?}");
}

fn ops_of(theme: &Theme) -> Vec<Op> {
    ops(theme)
}

// ---- The frame ---------------------------------------------------------------------------------

#[test]
fn a_frame_is_what_the_contract_says() {
    let (theme, _d) = load(
        "frame",
        r##"
        local function same(a, b, where)
            if a ~= b then error(where .. ": " .. tostring(a) .. " ~= " .. tostring(b), 2) end
        end
        return { api = 1, name = "T",
            options = { { id = "living", type = "toggle", default = true } },
            layers = { overlay = { draw = function(draw, frame)
                same(frame.width, 400, "width") same(frame.height, 300, "height")
                same(frame.time, 12.5, "time") same(frame.dt, 0.016, "dt")
                same(frame.motion, true, "motion") same(frame.settled, false, "settled")
                same(frame.active, true, "active")
                same(frame.pointer.x, 30, "pointer.x") same(frame.pointer.y, 40, "pointer.y")
                same(frame.ctx.dark, true, "ctx.dark") same(frame.ctx.options.living, false, "ctx.options")
                same(frame.keys, nil, "keys") same(frame.value, nil, "value")
                same(#frame.events, 3, "events")
                local press, result, option = frame.events[1], frame.events[2], frame.events[3]
                same(press.kind, "press", "kind") same(press.age, 0.5, "age")
                same(press.x, 11, "x") same(press.y, 12, "y")
                same(press.rect.x, 1, "rect.x") same(press.rect.y, 2, "rect.y")
                same(press.rect.w, 30, "rect.w") same(press.rect.h, 40, "rect.h")
                same(press.page, "converter", "page") same(press.source, "key", "source")
                same(press.via, "pointer", "via")
                same(press.key.id, 7, "key.id") same(press.key.kind, "equals", "key.kind")
                same(result.kind, "result", "kind") same(result.age, 0.25, "age")
                same(result.x, 16, "x") same(result.y, 22, "y")
                same(result.source, nil, "source") same(result.key, nil, "key")
                same(option.kind, "option", "kind") same(option.page, "settings", "page")
                same(option.id, "palette", "id") same(option.value, "ember", "value")
                same(press.action, "clear", "action") same(result.action, nil, "action")
                -- Told, not asked: the frame can't be written to.
                for _, t in { frame, frame.events, press, press.rect, press.key, frame.pointer, frame.ctx } do
                    if pcall(function() t.x = 1 end) then error("writable") end
                end
            end } },
        }"##,
    );
    let mut press = Event::at(EventKind::Press, Page::Converter, [1.0, 2.0, 30.0, 40.0]);
    (press.x, press.y) = (11.0, 12.0);
    press.source = Some(PressSource::Key);
    press.via = Some(Via::Pointer);
    press.action = Some(gmnb_theme::events::Action::Clear);
    press.key = Some((Some(7), KeyKind::Equals));
    let result = Event::at(EventKind::Result, Page::Calculator, [1.0, 2.0, 30.0, 40.0]);
    let mut option = Event::at(EventKind::Option, Page::Settings, [0.0; 4]);
    option.option = Some(("palette".into(), OptionValue::Text("ember".into())));
    let f = Frame {
        time: 12.5,
        dt: 0.016,
        pointer: Some((30.0, 40.0)),
        events: vec![(0.5, &press), (0.25, &result), (0.0, &option)],
        ..frame()
    };
    let ctx = Ctx {
        dark: true,
        options: [("living".to_string(), OptionValue::Bool(false))].into(),
        ..Ctx::default()
    };
    if let Err(e) = theme.draw(LayerKind::Overlay, &ctx, &f) {
        panic!("{}", message(e));
    }
}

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

#[test]
fn a_keypad_frame_lists_its_cells_and_place_moves_them() {
    let (theme, _d) = load(
        "keypad",
        r##"
        local seen = {}
        return { api = 1, name = "T", layers = { keypad = {
            place = function(key, frame)
                assert(frame.keys[key.row * 2 + key.col + 1] == key)
                if key.id == 1 then return nil end
                if key.id == 2 then return { dy = 16, opacity = 0.5 } end
                if key.id == 3 then return { dx = -4, scale = 0.9 } end
                return { opacity = 0 }
            end,
            draw = function(draw, frame)
                local keys = frame.keys
                assert(#keys == 4)
                local k = keys[2]
                assert(k.id == 2 and k.kind == "number" and k.row == 0 and k.col == 1 and k.radius == 4)
                assert(k.rect.x == 50 and k.rect.y == 0 and k.rect.w == 46 and k.rect.h == 36)
                assert(keys[4].id == nil and keys[4].kind == "other" and keys[4].enabled == false)
                -- The same tables every frame, while the layout stands.
                if seen[1] then assert(seen[1] == keys and seen[2] == k) end
                seen[1], seen[2] = keys, k
                for _, key in keys do
                    if key.hovered then draw:rect(key.rect.x, key.rect.y, 1, 1, "#ff0000") end
                    if key.pressed then draw:rect(key.rect.x, key.rect.y, 2, 2, "#00ff00") end
                    if key.checked then draw:rect(key.rect.x, key.rect.y, 3, 3, "#0000ff") end
                end
                assert(not pcall(function() k.hovered = true end))
                assert(not pcall(function() k.rect.x = 0 end))
            end,
        } } }"##,
    );
    let mut cells = vec![cell(1, 0, 0), cell(2, 0, 1), cell(3, 1, 0), cell(4, 1, 1)];
    cells[3].id = None;
    cells[3].kind = KeyKind::Other;
    cells[3].enabled = false;
    let draw = |cells: &[KeyCell], layout: u64, motion: bool| {
        let f = Frame {
            motion,
            keys: Some(Keys {
                pad: 1,
                layout,
                cells,
            }),
            ..frame()
        };
        match theme.draw(LayerKind::Keypad, &Ctx::default(), &f) {
            Ok(d) => d,
            Err(e) => panic!("{}", message(e)),
        }
    };
    let drawn = draw(&cells, 1, true);
    assert!(drawn.list.is_empty());
    assert_eq!(
        drawn.places,
        [
            None,
            Some(Placement {
                dx: 0.0,
                dy: 16.0,
                scale: 1.0,
                opacity: 0.5
            }),
            Some(Placement {
                dx: -4.0,
                dy: 0.0,
                scale: 0.9,
                opacity: 1.0
            }),
            Some(Placement {
                dx: 0.0,
                dy: 0.0,
                scale: 1.0,
                opacity: 0.0
            }),
        ]
    );
    // States change in place.
    cells[1].hovered = true;
    cells[2].pressed = true;
    cells[2].checked = true;
    let drawn = draw(&cells, 1, true);
    assert_eq!(drawn.list.ops.len(), 3);
    cells[1].hovered = false;
    assert_eq!(draw(&cells, 1, true).list.ops.len(), 2);
    // `place` is not called under reduced motion.
    assert!(draw(&cells, 1, false).places.is_empty());
}

/// R7-B-1: the toolkit draws each placed key (its style's shadows, its
/// text) again at the size `place` gives it, and none of that is charged
/// to `draw`: 35 keys with 8 shadows of a blur of 30, placed at scale 20,
/// took the software renderer 16 s for one frame (at 50, over 100 s).
/// What the keys may cover together is bounded.
#[test]
fn place_cannot_scale_the_keys_past_what_they_may_cover() {
    let (theme, _d) = load(
        "place-scale",
        r##"
        return { api = 1, name = "T", layers = { keypad = {
            place = function(key, frame)
                if key.id == 4 then return { scale = 0.5 } end
                return { scale = 100, opacity = 0.5 }
            end,
            draw = function(draw, frame) return 0 end,
        } } }"##,
    );
    let cells = vec![cell(1, 0, 0), cell(2, 0, 1), cell(3, 1, 0), cell(4, 1, 1)];
    let f = Frame {
        keys: Some(Keys {
            pad: 1,
            layout: 1,
            cells: &cells,
        }),
        ..frame()
    };
    let drawn = theme.draw(LayerKind::Keypad, &Ctx::default(), &f).unwrap();
    let area = |c: &KeyCell| c.rect[2] * c.rect[3];
    let own: f32 = cells.iter().map(area).sum();
    let covered: f32 = cells
        .iter()
        .zip(&drawn.places)
        .map(|(c, p)| area(c) * p.map_or(1.0, |p| p.scale * p.scale))
        .sum();
    assert!(
        covered <= 2.25 * own * 1.001,
        "{covered} of {own}: {drawn:?}"
    );
    assert!(drawn.places.iter().flatten().all(|p| p.scale <= 4.0));
    // Still a place: bigger than at rest, and the key that asked for less
    // is still smaller.
    assert!(drawn.places[1].unwrap().scale > 1.0);
    assert!(drawn.places[3].unwrap().scale < 1.0);

    // A show or a hop of every key a little larger is left as it is.
    let (theme, _d) = load(
        "place-hop",
        r##"
        return { api = 1, name = "T", layers = { keypad = {
            place = function(key, frame) return { scale = 1.3, dy = -4 } end,
            draw = function(draw, frame) return 0 end,
        } } }"##,
    );
    let drawn = theme.draw(LayerKind::Keypad, &Ctx::default(), &f).unwrap();
    assert!(drawn.places.iter().flatten().all(|p| p.scale == 1.3));
}

#[test]
fn a_keypad_whose_layout_changes_gets_new_cells() {
    let (theme, _d) = load(
        "relayout",
        r##"
        return { api = 1, name = "T", layers = { keypad = { draw = function(draw, frame)
            for _, key in frame.keys do draw:rect(key.rect.x, key.rect.y, key.rect.w, key.rect.h, "#fff") end
        end } } }"##,
    );
    let mut cells = vec![cell(1, 0, 0), cell(2, 0, 1)];
    let rects = |cells: &[KeyCell], pad: u64, layout: u64| {
        let f = Frame {
            keys: Some(Keys { pad, layout, cells }),
            ..frame()
        };
        let drawn = theme.draw(LayerKind::Keypad, &Ctx::default(), &f).unwrap();
        drawn
            .list
            .ops
            .iter()
            .map(|op| match op {
                Op::Rect { rect, .. } => rect[0],
                _ => -1.0,
            })
            .collect::<Vec<f32>>()
    };
    assert_eq!(rects(&cells, 1, 1), [0.0, 50.0]);
    cells[1].rect[0] = 70.0;
    cells.push(cell(3, 0, 2));
    assert_eq!(rects(&cells, 1, 2), [0.0, 70.0, 100.0]);
    // Another keypad has its own cells.
    assert_eq!(rects(&[cell(9, 0, 3)], 2, 1), [150.0]);
    assert_eq!(rects(&cells, 1, 2), [0.0, 70.0, 100.0]);
}

#[test]
fn place_shares_one_time_limit_and_a_failure_leaves_the_keys_alone() {
    let d = dir("placeslow");
    let limits = Limits {
        place: Duration::from_millis(30),
        ..patient()
    };
    let theme = load_in(
        &d,
        r##"
        return { api = 1, name = "T", layers = { keypad = {
            place = function(key)
                local t = os.clock()
                while os.clock() - t < 0.02 do end
                return { dy = 1 }
            end,
            draw = function(draw) draw:rect(0, 0, 1, 1, "#fff") end,
        } } }"##,
        limits,
    );
    let cells: Vec<KeyCell> = (0..8).map(|i| cell(i, 0, i as i32)).collect();
    let f = Frame {
        keys: Some(Keys {
            pad: 1,
            layout: 1,
            cells: &cells,
        }),
        ..frame()
    };
    // Eight calls of 20 ms don't fit 30 ms: no key is moved, and the
    // layer is still drawn.
    let drawn = theme.draw(LayerKind::Keypad, &Ctx::default(), &f).unwrap();
    assert!(drawn.places.is_empty());
    assert_eq!(drawn.list.ops.len(), 1);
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

#[test]
fn a_display_frame_hands_over_the_value_and_its_glyphs() {
    let (theme, _d) = load(
        "display",
        r##"
        return { api = 1, name = "T", layers = { display = { draw = function(draw, frame)
            local v = frame.value
            assert(v.text == "123" and #v.glyphs == 3 and v.size == 52)
            assert(v.rect.x == 100 and v.rect.w == 60 and v.band.x == 0 and v.band.w == 400)
            assert(v.error == false and v.align == "end" and v.role == "calculator")
            local g = v.glyphs[2]
            assert(g.index == 2 and g.x == 120 and g.y == 30 and g.w == 18 and g.h == 40)
            for _, glyph in v.glyphs do draw:glyph(glyph, "#ffffff") end
            if v.change then
                assert(v.change.kind == "replace" and v.change.from == 2)
                assert(#v.previous.glyphs == 2 and v.previous.size == 52 and v.previous.rect.x == 10)
                draw:push_opacity(1 - v.change.age)
                for _, glyph in v.previous.glyphs do draw:glyph(glyph, gmnb.linear({ colors = { "#fff", "#000" } })) end
                draw:pop()
                return 0
            end
            assert(v.previous == nil)
        end } } }"##,
    );
    let (now, old) = (glyphs(3, 100.0), glyphs(2, 10.0));
    let value = |version: u64, change: Option<f64>| DisplayValue {
        readout: 5,
        version,
        text: "123",
        glyphs: &now,
        band: [0.0, 26.0, 400.0, 48.0],
        error: false,
        align_end: true,
        role: Role::Calculator,
        change: change.map(|age| (ChangeKind::Replace, age, 2)),
        previous: change.map(|_| &old),
    };
    let draw = |v: DisplayValue| {
        let f = Frame {
            value: Some(v),
            ..frame()
        };
        match theme.draw(LayerKind::Display, &Ctx::default(), &f) {
            Ok(d) => d,
            Err(e) => panic!("{}", message(e)),
        }
    };
    let rest = draw(value(1, None));
    assert_eq!(rest.again, None);
    assert_eq!(
        rest.list.ops,
        (0..3)
            .map(|index| Op::Glyph {
                previous: false,
                index,
                paint: color("#ffffff")
            })
            .collect::<Vec<_>>()
    );
    // A change: the old value's glyphs can be drawn too, and its age moves on.
    for age in [0.0, 0.25] {
        let changing = draw(value(2, Some(age)));
        assert_eq!(changing.again, Some(0.0));
        assert_eq!(changing.list.ops[3], Op::PushOpacity(1.0 - age as f32));
        assert!(matches!(
            &changing.list.ops[4],
            Op::Glyph {
                previous: true,
                index: 0,
                paint: Paint::Gradient(_)
            }
        ));
        assert_eq!(changing.list.ops.len(), 7);
    }
    // And when it is over, they are gone.
    assert_eq!(draw(value(3, None)).list.ops.len(), 3);
}

// ---- Previews -------------------------------------------------------------------------------------

#[test]
fn a_preview_draws_a_tile_for_one_choice() {
    let (theme, _d) = load(
        "preview",
        r##"
        return { api = 1, name = "T", options = {
            { id = "palette", type = "choice", choices = { { id = "a" }, { id = "b" } },
              preview = function(draw, frame, choice)
                  assert(frame.width == 96 and frame.height == 56 and frame.ctx.dark == true)
                  if choice == "b" then error("no b") end
                  draw:rounded_rect(0, 0, frame.width, frame.height, 12, "#ff0000")
                  draw:push_opacity(0.5)
              end },
            { id = "plain", type = "choice", choices = { { id = "a" } } },
        } }"##,
    );
    let ctx = Ctx {
        dark: true,
        ..Ctx::default()
    };
    let option = &theme.def.options[0];
    assert!(matches!(
        &option.kind,
        OptionKind::Choice {
            preview: Some(_),
            ..
        }
    ));
    let tile = theme.preview(option, "a", &ctx).unwrap();
    assert_eq!(
        tile.ops,
        [
            Op::RoundedRect {
                rect: [0.0, 0.0, 96.0, 56.0],
                radius: Radius::all(12.0),
                paint: color("#ff0000")
            },
            Op::PushOpacity(0.5),
            Op::Pop,
        ]
    );
    assert!(matches!(
        theme.preview(option, "b", &ctx),
        Err(ThemeError::Runtime { .. })
    ));
    assert!(matches!(
        theme.preview(&theme.def.options[1], "a", &ctx),
        Err(ThemeError::Unsupported(_))
    ));
}

// ---- The built-in themes ----------------------------------------------------------------------------

fn built_in(id: &str, limits: Limits) -> Theme {
    Theme::load_ready(Source::built_in(id).unwrap(), limits).unwrap()
}

#[test]
fn a_theme_without_layers_has_none() {
    let (theme, _dir) = load("no-layers", "return { api = 1, name = 'Plain' }");
    assert!(theme.def.layers.is_empty());
    assert!(theme.hooks().is_empty());
    for kind in LayerKind::ALL {
        assert!(!theme.draws(kind));
        assert_eq!(
            theme.draw(kind, &Ctx::default(), &frame()),
            Err(Failure::Off)
        );
    }
    assert!(theme.api().pictures().is_empty());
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
/// they draw at rest and mid-animation, what they ask for, and what a
/// frame costs. (The limits are of processor time, so a shared machine
/// taking the processor away for a while fails nothing here.)
#[test]
fn auroras_layers_draw_within_their_limits() {
    let theme = built_in("aurora", common::limits());
    assert_eq!(
        theme
            .hooks()
            .iter()
            .map(|h| h.0.as_str())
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
    // The limit is 8 ms a frame; a frame is a small part of it.
    let limit = Limits::default().frame.as_secs_f64() * 1000.0;
    assert!(background_ms < limit / 4.0 && keypad_ms < limit / 4.0 && display_ms < limit / 4.0);
    assert!(
        theme
            .hooks()
            .iter()
            .all(|(_, strikes, off)| *strikes == 0 && !off)
    );
    let notes = theme.take_draw_notes();
    assert!(notes.is_empty(), "{notes:?}");
    // Its busiest frames cost within what a frame may to draw. The
    // aurora is one field behind one mask and a gradient that runs
    // straight down: standing, its background is 5.5% of what a frame
    // may; with thirteen rays up at once, the dearest frame here, 9%.
    // (0.2's four blobs and two veils, radial gradients the software
    // renderer draws at 5 ms the window each, were a fifth standing and
    // over half at their dearest. `tests/aurora.rs` has the rest: 11% for
    // a result after = or a new palette, 20% with all of it at once.)
    let busiest = theme.api().busiest_frame();
    println!(
        "aurora: the busiest frame cost {:.1}% of what one may",
        busiest * 100.0
    );
    assert!(busiest > 0.0 && busiest < 0.3, "{busiest}");
}

/// What a call costs the software renderer is not only what it covers
/// (R6-B): a box shadow's blur, a clip that is a mask of its own for all
/// that is drawn inside it, and the font a text is set in, whatever little
/// each covers. Measured with the cairo renderer, one 760 × 640 frame each:
/// 200 outset shadows of 4 × 4 px blurred by 100, 1.7 s (the area charged
/// 3%); 20 inset ones over the window, 2.5 s for 0.86; 600 window-sized
/// rectangles inside 30 rounded, turned clips, 0.8 s for 0.76; 64 texts of
/// 64 weights, 0.3 s for nothing.
#[test]
fn what_a_call_costs_is_more_than_what_it_covers() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("more", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");

    // A box shadow's blur: by its radius, however little it covers.
    let shadows = |n: u32, x: &str, size: u32, blur: u32| {
        format!(
            "for _ = 1, {n} do draw:shadow(100, 100, {size}, {size}, 8, {{ {x}blur = {blur}, color = '#000' }}) end"
        )
    };
    over(cost(&shadows(200, "", 4, 100)).unwrap_err());
    over(cost(&shadows(20, "inset = true, ", 760, 100)).unwrap_err());
    over(cost(&shadows(20, "inset = true, ", 200, 100)).unwrap_err());
    // Three over the window are drawn, twelve (8 ms each, 98 in all) are not.
    assert!(cost(&shadows(3, "inset = true, ", 760, 100)).is_ok());
    over(cost(&shadows(12, "inset = true, ", 760, 100)).unwrap_err());
    // A small blur is cheap: thirty of 18 px, a key's (0.45 ms each).
    let keys = cost(&shadows(30, "", 60, 18)).unwrap();
    assert!((0.1..0.35).contains(&keys), "{keys}");
    assert!(cost(&shadows(300, "", 60, 2)).unwrap() < 0.9);
    // What can't be seen costs nothing: off the layer.
    assert_eq!(
        cost(
            "for _ = 1, 1000 do draw:shadow(5000, 5000, 20, 20, 4, { blur = 100, color = '#000' }) end"
        ),
        Ok(0.0)
    );
    // Through the transforms in force: scaled up, a blur is wider.
    over(
        cost("draw:scale(10) for _ = 1, 20 do draw:shadow(10, 10, 20, 20, 4, { blur = 10, color = '#000' }) end")
            .unwrap_err(),
    );

    // A clip that is a mask: each one open adds to all that is drawn in it.
    let nest = |clip: &str, depth: u32, rects: u32| {
        format!(
            "draw:translate(380, 320) for _ = 1, {depth} do {clip} end \
             for _ = 1, {rects} do draw:rect(-380, -320, 760, 640, '#f00') end"
        )
    };
    let rounded = "draw:push_clip(-370, -310, 740, 620, 40)";
    let turned = "draw:rotate(0.1) draw:push_clip(-370, -310, 740, 620)";
    let both = "draw:rotate(0.1) draw:push_clip(-370, -310, 740, 620, 40)";
    let plain = "draw:push_clip(-370, -310, 740, 620)";
    let quarter = "draw:rotate(90) draw:push_clip(-300, -300, 600, 600)";
    for clip in [rounded, turned, both] {
        assert!(cost(&nest(clip, 1, 400)).is_ok(), "{clip}");
        over(cost(&nest(clip, 30, 400)).unwrap_err());
    }
    // A box stays a box, however many, and through a quarter turn.
    for clip in [plain, quarter] {
        let c = cost(&nest(clip, 30, 400)).unwrap();
        assert!(c < 0.6, "{clip}: {c}");
    }

    // Fonts: the first few of a frame are free, the toolkit makes each of
    // the rest.
    let weights = |n: u32, call: &str| {
        format!(
            "for i = 1, {n} do {call}('Hello', 1, 1, {{ size = 1, weight = 10 + i * 15 }}, '#fff') end"
        )
    };
    over(cost(&weights(64, "draw:text")).unwrap_err());
    assert!(cost(&weights(8, "draw:text")).unwrap() < 0.02);
    assert!(cost(&weights(20, "draw:text")).unwrap() < 0.7);
    over(cost(&weights(40, "draw:text")).unwrap_err());
    // Measuring is making it too.
    over(
        cost("for i = 1, 60 do draw:text_size('Hello', { weight = 10 + i * 15 }) end").unwrap_err(),
    );
    // One font as often as a frame likes (the text caps still stand).
    let one =
        cost("for _ = 1, 64 do draw:text('Hello', 1, 1, { size = 1, weight = 300 }, '#fff') end")
            .unwrap();
    assert!(one < 0.01, "{one}");
    // A size, an italic, a variation or a family makes another.
    over(cost("for i = 1, 60 do draw:text('Hi', 1, 1, { size = 1 + i }, '#fff') end").unwrap_err());
    over(
        cost(
            "for i = 1, 60 do draw:text('Hi', 1, 1, { variations = { opsz = 8 + i } }, '#fff') end",
        )
        .unwrap_err(),
    );
    over(
        cost("for i = 1, 60 do draw:text('Hi', 1, 1, { family = 'F' .. i }, '#fff') end")
            .unwrap_err(),
    );

    // A blend is charged by its mode: hue took 19 ms of the software
    // renderer over the window, multiply 6.
    let blends = |mode: &str, n: u32| {
        format!(
            "for _ = 1, {n} do draw:push_blend('{mode}') draw:rect(0, 0, 9, 9, '#f00') draw:pop() \
             draw:rect(0, 0, 9, 9, '#00f') draw:pop() end"
        )
    };
    assert!(cost(&blends("multiply", 18)).is_ok());
    over(cost(&blends("multiply", 22)).unwrap_err());
    assert!(cost(&blends("hue", 5)).is_ok());
    over(cost(&blends("hue", 6)).unwrap_err());
    assert!(cost(&blends("color-dodge", 9)).is_ok());
    over(cost(&blends("color-dodge", 11)).unwrap_err());

    // A picture repeated is made whole each time, whatever of it is seen:
    // 200 tiles of 10 × 10 px of a 2048 × 2048 still took 750 ms.
    let tiles = |side: u32, n: u32| {
        let (theme, _d) = background(
            "tiles",
            &format!("local g = gmnb.image('grain{side}.png')"),
            &format!("for i = 1, {n} do draw:tile(g, i % 700, 0, 10, 10) end"),
        );
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    over(tiles(512, 400).unwrap_err());
    assert!(tiles(512, 40).unwrap() > 0.1);
    // A small one over the window, as themes use one (a grain), is cheap;
    // a thousand calls of it are not (the probe: 0.1 to 0.4 ms a call
    // however small, 100 ms and more for a thousand).
    let grain = {
        let (theme, _d) = background(
            "grain",
            "local g = gmnb.image('grain16.png')",
            "draw:tile(g, 0, 0, frame.width, frame.height)",
        );
        theme
            .draw(LayerKind::Background, &Ctx::default(), &window)
            .map(|_| theme.api().frame_cost())
            .unwrap()
    };
    assert!(grain < 0.02, "{grain}");
    assert!(tiles(16, 1000).is_err(), "a thousand tiny tiles");
    // What is not seen costs nothing.
    let (theme, _d) = background(
        "tiles_off",
        "local g = gmnb.image('grain512.png')",
        "for i = 1, 1000 do draw:tile(g, 5000, 5000, 10, 10) end",
    );
    theme
        .draw(LayerKind::Background, &Ctx::default(), &window)
        .unwrap();
    assert_eq!(theme.api().frame_cost(), 0.0);
}

/// R7-A-1: a mask that is the inverse of its alpha takes the software
/// renderer far more than a plain one, and more the smaller the mask is:
/// the window drawn through a mask of 4 × 4 px, 15 to 19 ms each (36 of
/// them, 0.6 s of the main thread, for the 2.7% each the plain mask's
/// charge gave them); through a mask of the window's size, 5.7 ms; through
/// an alpha one, 0.3. Each is charged by its mode.
#[test]
fn an_inverted_alpha_mask_is_charged_by_what_it_costs() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("masks", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    let masks = |mode: &str, n: u32| {
        format!(
            "for _ = 1, {n} do draw:push_mask('{mode}') draw:rect(0, 0, 4, 4, '#fff') draw:pop() \
             draw:rect(0, 0, frame.width, frame.height, '#00f') draw:pop() end"
        )
    };
    // Plain ones are as they were: dozens of the window.
    for mode in ["alpha", "luminance", "inverted-luminance"] {
        assert!(cost(&masks(mode, 30)).is_ok(), "{mode}");
    }
    // The inverse of alpha: five of the window are drawn, six are not.
    assert!(cost(&masks("inverted-alpha", 5)).is_ok());
    over(cost(&masks("inverted-alpha", 6)).unwrap_err());
    over(cost(&masks("inverted-alpha", 36)).unwrap_err());
    // What is drawn small through it costs little.
    assert!(
        cost(
            "for i = 1, 30 do draw:push_mask('inverted-alpha') draw:rect(0, 0, 4, 4, '#fff') draw:pop() \
             draw:rect(i, 0, 20, 20, '#00f') draw:pop() end"
        )
        .unwrap()
            < 0.2
    );
}

/// R7-A-2: the toolkit makes a glyph of each character a frame sets in a
/// font the first time, and a font for each script it finds in them: 64
/// texts of 85 different ideographs, in sizes that change each frame, took
/// 170 ms of the main thread for the 2.4% the area charged; a text of a
/// dozen scripts in each of the 8 free fonts, 100 ms for 0.4%. Each
/// character a font hasn't had, and each script that needs a font of its
/// own, is charged.
#[test]
fn characters_and_scripts_are_charged_each_time_a_font_has_them_new() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("chars", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    let ideographs = "local function str(i) local t = {} \
         for k = 0, 84 do t[#t + 1] = utf8.char(0x4E00 + i * 97 + k * 3) end \
         return table.concat(t) end";
    // 5440 ideographs, in 8 sizes or in one.
    over(
        cost(&format!(
            "{ideographs} for i = 1, 64 do draw:text(str(i), 0, 1, {{ size = 8 + i % 8 }}, '#fff') end"
        ))
        .unwrap_err(),
    );
    over(
        cost(&format!(
            "{ideographs} for i = 1, 64 do draw:text(str(i), 0, 1, {{ size = 12 }}, '#fff') end"
        ))
        .unwrap_err(),
    );
    // ... or one text of them at 64 scales, or turns: a glyph for each.
    over(
        cost(&format!(
            "{ideographs} local s = str(1) for i = 1, 64 do draw:save() draw:scale(1 + i * 0.01) \
             draw:text(s, 0, 1, {{ size = 12 }}, '#fff') draw:restore() end"
        ))
        .unwrap_err(),
    );
    over(
        cost(&format!(
            "{ideographs} local s = str(1) for i = 1, 64 do draw:save() draw:rotate(i * 0.5) \
             draw:text(s, 0, 1, {{ size = 12 }}, '#fff') draw:restore() end"
        ))
        .unwrap_err(),
    );
    // ... or measured: the toolkit makes the glyph to say how wide it is.
    over(
        cost(&format!(
            "{ideographs} for i = 1, 64 do draw:text_size(str(i), {{ size = 12 }}) end \
             draw:rect(0, 0, 1, 1, '#fff')"
        ))
        .unwrap_err(),
    );
    // A page of Latin, a label of ideographs, in one font: little.
    let page = cost(
        "local t = {} for k = 0, 255 do t[#t + 1] = string.char(33 + k % 90) end \
         for i = 1, 64 do draw:text(table.concat(t), 0, 1, { size = 12 }, '#fff') end",
    )
    .unwrap();
    assert!(page < 0.1, "{page}");
    let label = cost(&format!(
        "{ideographs} for i = 1, 4 do draw:text(str(1), 0, 1, {{ size = 12 }}, '#fff') end"
    ))
    .unwrap();
    assert!(label < 0.1, "{label}");
    // Every script in each of the 8 free fonts: 100 ms, almost all a frame
    // may have; in ten, over.
    let mix = "漢字かな한글ไทยעבריתहिन्दीالعربية😀🎉🔥ﷺ𓀀∑ℵ";
    let eight = cost(&format!(
        "for i = 1, 8 do draw:text('{mix}', 0, 1, {{ size = 12 + i }}, '#fff') end"
    ))
    .unwrap();
    assert!((0.7..1.0).contains(&eight), "{eight}");
    over(
        cost(&format!(
            "for i = 1, 10 do draw:text('{mix}', 0, 1, {{ size = 12 + i }}, '#fff') end"
        ))
        .unwrap_err(),
    );
    // The scripts the toolkit has fonts for at no cost to speak of are free:
    // Greek, Cyrillic, the maths and the arrows, in each of 8 sizes.
    let cheap = cost(
        "for i = 1, 8 do draw:text('αβγδ абвг −√π⌫÷×≤≥ ←→↑↓ …—', 0, 1, { size = 12 + i }, '#fff') end",
    )
    .unwrap();
    assert!(cheap < 0.2, "{cheap}");
    // ... but one font may have a few.
    let few = cost(&format!(
        "for i = 1, 8 do draw:text('{mix}', 0, 1, {{ size = 12 }}, '#fff') end"
    ))
    .unwrap();
    assert!((0.05..0.4).contains(&few), "{few}");
    // The characters of a calculator, many times: nothing.
    let digits = cost(
        "for i = 1, 64 do draw:text('0123456789.,+-×÷=%', 0, 1, { size = 12 + i % 4 }, '#fff') end",
    )
    .unwrap();
    assert!(digits < 0.1, "{digits}");
}

/// What a shadow costs the software renderer is what the probe measures
/// (`apps/gmnb/src/layers/costprobe.rs`, `tools/theming/README.md`), by its
/// blur, its corners and whether it is inset, not by its blur alone: a
/// shadow under each of 36 keys at a blur of 30 (1.1 ms each, 40 in all) is
/// drawn, as is a glass keypad's two for each of 30 keys (an ambient blur of
/// 24 and a contact blur of 6, 27 ms); what really takes the toolkit long
/// is not: 20 window-sized inset shadows blurred by 100 (8 ms each), a
/// hundred tiny outset ones blurred by 100 (5.8 ms each), a hundred
/// 110 x 60 px ones with a blur of 50 (3 ms each).
#[test]
fn a_shadow_under_every_key_is_drawn_and_a_hostile_one_is_not() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("keys", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");

    // A shadow under each of 36 keys at a blur of 30, 40 ms of the 100.
    let keys = cost(
        "for i = 0, 35 do draw:shadow(10 + (i % 6) * 120, 10 + (i // 6) * 100, 110, 90, 6, { blur = 30, y = 4, color = '#00000080' }) end",
    )
    .unwrap();
    assert!((0.2..0.7).contains(&keys), "{keys}");
    // The same, inset.
    assert!(
        cost("for i = 0, 35 do draw:shadow(10 + (i % 6) * 120, 10 + (i // 6) * 100, 110, 90, 6, { blur = 30, inset = true, color = '#00000080' }) end")
            .unwrap()
            < 0.7
    );
    // A glass keypad: two shadows a key, 30 keys.
    let glass = cost(
        "for i = 0, 29 do local x, y = 10 + (i % 6) * 120, 10 + (i // 6) * 100 \
         draw:shadow(x, y, 110, 60, 8, { blur = 24, y = 8, color = '#00000060' }) \
         draw:shadow(x, y, 110, 60, 8, { blur = 6, y = 2, color = '#00000080' }) end",
    )
    .unwrap();
    assert!((0.2..0.6).contains(&glass), "{glass}");
    // Panels: a few large shadows with a wide blur are drawn the way the
    // toolkit draws them, by their corners.
    assert!(
        cost("for i = 0, 1 do draw:shadow(10, 10 + i * 310, 700, 300, 12, { blur = 40, y = 8, color = '#00000080' }) end")
            .unwrap()
            < 0.1
    );

    // The hostile ones.
    over(
        cost("for i = 1, 20 do draw:shadow(0, 0, 760, 640, 8, { blur = 100, inset = true, color = '#000' }) end")
            .unwrap_err(),
    );
    over(
        cost(
            "for i = 1, 100 do draw:shadow(100, 100, 4, 4, 2, { blur = 100, color = '#000' }) end",
        )
        .unwrap_err(),
    );
    over(
        cost("for i = 1, 100 do draw:shadow(100, 100, 110, 60, 8, { blur = 50, color = '#000' }) end")
            .unwrap_err(),
    );
    // Corners as large as a box lets them be, outset: the toolkit blurs the
    // whole of it (740 x 740 at a blur of 30, 8 ms; 12 of them, 100).
    over(
        cost("for i = 1, 20 do draw:shadow(10, 10, 740, 620, 310, { blur = 30, color = '#000' }) end")
            .unwrap_err(),
    );
}

/// A glass keypad (round 7's hunter D): two shadows a key, an ambient one
/// with a blur of 24 and a contact one with a blur of 6, on 30 keys of
/// 110 x 60 px, radius 12 (27 ms in all, refused at 102% before).
#[test]
fn a_glass_keypad_with_two_shadows_a_key_is_drawn() {
    let (theme, _d) = background(
        "glasskeys",
        "",
        r##"for i = 0, 29 do
            local x, y, w, h, r = (i % 6) * 118 + 6, (i // 6) * 68 + 6, 110, 60, 12
            draw:shadow(x, y, w, h, r, { y = 10, blur = 24, spread = -6, color = gmnb.alpha("#000000", 0.30) })
            draw:shadow(x, y, w, h, r, { y = 2, blur = 6, spread = 0, color = gmnb.alpha("#000000", 0.35) })
            draw:rounded_rect(x, y, w, h, r, gmnb.linear({ angle = 180, colors = { "#ffffff30", "#ffffff20" } }))
            draw:border(x, y, w, h, r, 1, "#ffffff40")
        end"##,
    );
    let f = Frame::sized(760.0, 640.0);
    if let Err(e) = theme.draw(LayerKind::Background, &Ctx::default(), &f) {
        panic!("{}", message(e));
    }
    let share = theme.api().frame_cost();
    // 27 ms of the 100 it may spend.
    assert!((0.2..0.7).contains(&share), "{share}");
}

/// R7-A-3, R7-A-4: the large corners of a box shadow and of a rounded
/// rectangle cost the software renderer more than the area they cover:
/// ten inset shadows of 740 × 620 px with corners of 300, blurred by 3,
/// took 47 ms (172 of them, 0.8 s, for what the blur's charge and the area
/// made of them); with corners of 20, 2. 400 gradient rectangles of
/// 200 × 200 px with corners of 100 took 67 ms, with none 9 (0.17 ms each:
/// 700 ms of the 4096 calls a frame has, for the 0.8 the area charged).
#[test]
fn large_corners_are_charged_by_their_radius() {
    let window = Frame::sized(760.0, 640.0);
    let cost = |body: &str| -> Result<f64, String> {
        let (theme, _d) = background("corners", "", body);
        match theme.draw(LayerKind::Background, &Ctx::default(), &window) {
            Ok(_) => Ok(theme.api().frame_cost()),
            Err(e) => Err(message(e)),
        }
    };
    let over = |e: String| assert!(e.contains("what one may to draw"), "{e}");
    let shadows = |n: u32, inset: bool, r: u32, blur: u32| {
        format!(
            "for _ = 1, {n} do draw:shadow(10, 10, 740, 620, {r}, {{ inset = {inset}, blur = {blur}, color = '#000' }}) end"
        )
    };
    // Corners of 300: 13 inset shadows over the window, not 40.
    assert!(cost(&shadows(10, true, 300, 3)).is_ok());
    over(cost(&shadows(40, true, 300, 3)).unwrap_err());
    over(cost(&shadows(40, false, 300, 10)).unwrap_err());
    // Corners a panel has, or a blur the toolkit doesn't make: as they were.
    assert!(cost(&shadows(100, true, 20, 3)).unwrap() < 0.8);
    assert!(cost(&shadows(20, true, 300, 2)).unwrap() < 0.3);
    // The radius is what the box leaves it: a thin bar's is its half.
    assert!(
        cost("for _ = 1, 40 do draw:shadow(10, 10, 740, 40, 300, { inset = true, blur = 3, color = '#000' }) end")
            .unwrap()
            < 0.5
    );

    // A scale that shrinks doesn't shrink the blur the toolkit makes of it:
    // 7400 × 6200 px at 0.1, blurred by 20, corners of 3000, took 5.8 ms.
    over(
        cost("draw:scale(0.1) for _ = 1, 40 do draw:shadow(100, 100, 7400, 6200, 3000, { inset = true, blur = 20, color = '#000' }) end")
            .unwrap_err(),
    );

    let rounded = |n: u32, size: u32, r: u32, paint: &str| {
        format!(
            "local g = {paint} for i = 1, {n} do draw:rounded_rect(10 + i % 500, 10, {size}, {size}, {r}, g) end"
        )
    };
    let gradient = "gmnb.linear({ colors = { '#000', '#fff' } })";
    assert!(cost(&rounded(400, 200, 100, gradient)).is_ok());
    over(cost(&rounded(1000, 200, 100, gradient)).unwrap_err());
    over(cost(&rounded(4000, 200, 100, "'#00000080'")).unwrap_err());
    // Keys: little.
    let keys = cost(&rounded(100, 60, 8, "'#336699'")).unwrap();
    assert!(keys < 0.1, "{keys}");
}

/// Gemini's third review, item 2: a picture's draw refused at its reach
/// (drawn past 10^8 pixels from the layer's origin; caught by `pcall`)
/// charges nothing. Its picture's cost was left for the next draw to pay.
#[test]
fn a_refused_picture_draw_charges_nothing_to_the_next() {
    let cost = |name: &str, body: &str| {
        let (t, _d) = background(name, "local p = gmnb.pixels(512, 512)", body);
        run(&t).unwrap_or_else(|e| panic!("{e:?}"));
        t.api().frame_cost()
    };
    // (Under a scale of 100: a coordinate is 10^7 at most.)
    let plain = cost(
        "charge-plain",
        "draw:save() draw:scale(100, 100) draw:restore() draw:rect(0, 0, 10, 10, '#ffffff')",
    );
    let after = cost(
        "charge-after",
        "draw:save() draw:scale(100, 100) \
         local ok = pcall(function() draw:image(p, 1e7, 0, 10, 10) end) \
         draw:restore() assert(not ok) draw:rect(0, 0, 10, 10, '#ffffff')",
    );
    assert_eq!(after, plain, "the refused picture's cost, paid by the rect");
}

/// Astra's eighth review, item 1: a blur is held to 100 as written, as 0.3
/// held it, and on screen (its radius through the transform in force, and
/// the window's scale) to 1,000 pixels. Round 7 held it to 100 with the
/// scales that enlarge, and so refused blurs 0.3 drew: one of 60 under a
/// scale of 2 and its inverse (60 on screen), and one of 60 under a scale
/// of 2 (120). Past 1,000 the software renderer's surface grew to hundreds
/// of megabytes, and at 10,000 it crashed. Shadows keep 0.3's rule.
#[test]
fn a_blur_is_held_to_100_as_written_and_to_1000_on_screen() {
    let failed_at = |name: &str, body: &str, density: f32| {
        let (t, _d) = background(name, "", body);
        let frame = Frame { density, ..frame() };
        t.draw(LayerKind::Background, &Ctx::default(), &frame)
            .err()
            .map(message)
    };
    let failed = |name: &str, body: &str| failed_at(name, body, 1.0);
    let blur = |r: &str| {
        format!(
            "draw:push_clip(0, 0, 1, 1) draw:push_blur({r}) draw:rect(0, 0, 1e-3, 1e-3, '#ffffff') \
             draw:pop() draw:pop()"
        )
    };
    // As 0.3 drew them.
    for (name, before) in [
        ("blur-inverse", "draw:scale(2, 2) draw:scale(0.5, 0.5)"),
        ("blur-two", "draw:scale(2, 2)"),
        ("blur-four", "draw:scale(4, 4)"),
        (
            "blur-saved",
            "draw:save() draw:scale(50, 50) draw:restore()",
        ),
        (
            "blur-pushed",
            "draw:push_opacity(0.5) draw:scale(50, 50) draw:pop()",
        ),
    ] {
        assert_eq!(
            failed(name, &format!("{before} {}", blur("60"))),
            None,
            "{name}"
        );
    }
    // 1,000 on screen is drawn, where the frame's allowance holds its
    // surface (some 16 megapixels: a window of 3840 × 2160).
    let ten = format!("draw:scale(10, 10) {}", blur("100"));
    assert!(charged("blur-ten", &ten, 3840.0, 2160.0).is_ok());
    // Over 100 as written is drawn where it is within 1,000 on screen
    // (0.3 refused it whatever the scales; 0.4, round 23).
    let over = failed(
        "blur-written",
        &format!("draw:scale(0.5, 0.5) {}", blur("101")),
    );
    assert_eq!(over, None);
    // Over 1,000 on screen: just past it, turned, at a window's scale of
    // 2, and Gemini's fourth review's 10^12 (which the frame's cost alone
    // refused too).
    let words =
        "draw:push_blur: a blur of more than 1000 pixels on screen, with the transform in force";
    for (name, before, density) in [
        ("screen-past", "draw:scale(10.01, 10.01)", 1.0),
        ("screen-turned", "draw:scale(20, 20) draw:rotate(45)", 1.0),
        ("screen-dense", "draw:scale(6, 6)", 2.0),
        ("screen-far", "draw:scale(1e10, 1e10)", 1.0),
    ] {
        let r = if name == "screen-turned" { "60" } else { "100" };
        let refused = failed_at(name, &format!("{before} {}", blur(r)), density);
        assert!(
            refused.as_deref().is_some_and(|m| m.contains(words)),
            "{name}: {refused:?}"
        );
    }
    // A shadow's blur is held as 0.3 held it: to 100 with the scales that
    // enlarge, a smaller one taking nothing back.
    for (name, before) in [
        ("shadow-two", "draw:scale(2, 2)"),
        ("shadow-inverse", "draw:scale(2, 2) draw:scale(0.5, 0.5)"),
    ] {
        let refused = failed(
            name,
            &format!(
                "{before} draw:push_shadow({{ {{ x = 0, y = 0, blur = 60, color = '#000000' }} }}) \
                 draw:rect(0, 0, 1, 1, '#ffffff') draw:pop()"
            ),
        );
        assert!(
            refused.as_deref().is_some_and(|m| m.contains(
                "draw:push_shadow: a shadow blurred by more than 100 px, with the scales in force"
            )),
            "{name}: {refused:?}"
        );
    }
    // Gemini's fifth review, item 8: a box shadow's blur, held to 100 as
    // written as 0.3 held it, drawn at 14,000 on screen (cheaply). Its
    // sanity cap of 10^6 on screen is gone (round 23): the frame's cost
    // refuses one of 2 × 10^6 first.
    let shadow = |scale: &str, w: &str| {
        format!(
            "draw:scale({scale}, {scale}) draw:shadow(0, 0, {w}, {w}, 0, {{ blur = 100, color = '#000000' }})"
        )
    };
    assert_eq!(failed("box-shadow", &shadow("140", "1000")), None);
    let refused = failed("box-shadow-far", &shadow("20000", "1e-4"));
    assert!(
        refused
            .as_deref()
            .is_some_and(|m| m.contains("draw:shadow: a frame that would cost")),
        "{refused:?}"
    );
}

/// A frame's cost and what it holds off-screen, drawn in a `w × h` window
/// (a background), or why it was refused.
fn charged(name: &str, body: &str, w: f32, h: f32) -> Result<(f64, f64), String> {
    let (theme, _d) = background(name, "", body);
    let frame = Frame::sized(w, h);
    theme
        .draw(LayerKind::Background, &Ctx::default(), &frame)
        .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
        .map_err(message)
}

/// Astra's eighth review (a finding of item 1's measurement): a blur is
/// charged over the surface the software renderer blurs, what is seen of
/// what was drawn in it grown by 1.41 times its radius on screen on every
/// side, not over what is seen of it. 800 blurs of 100, each over a pixel and
/// clipped to it, took the renderer 3.0 s of a frame, and 100 of 300 on
/// screen 5.4 s: each was charged as a pixel, the frame some 0.05% of its
/// allowance. A shadow's blurs too: 800 blurred by 100 over a pixel, 2.8 s.
/// (In the app: the renderer's own share, the frame-cost probe's, is some
/// half of it.)
/// What 0.3 drew at a usual cost is charged as before: a blur of 100 over
/// the window, 300 points.
#[test]
fn a_blur_is_charged_over_the_surface_it_blurs() {
    let tiny = |n: u32, scale: f64, open: &str| {
        let side = 1.0 / scale;
        format!(
            "draw:scale({scale}, {scale}) for _ = 1, {n} do draw:push_clip(0, 0, {side}, {side}) {open} \
             draw:rect(0, 0, {side}, {side}, '#ff0000') draw:pop() draw:pop() end"
        )
    };
    let blur = "draw:push_blur(100)";
    let shadow = "draw:push_shadow({ { x = 0, y = 0, blur = 100, color = '#000000' } })";
    for (name, n, scale, open) in [
        ("tiny-blurs", 800, 1.0, blur),
        ("tiny-blurs-300", 100, 3.0, blur),
        ("tiny-shadows", 800, 1.0, shadow),
    ] {
        let e = charged(name, &tiny(n, scale, open), 760.0, 640.0).unwrap_err();
        assert!(e.contains("a frame that would cost"), "{name}: {e}");
    }
    // Each is charged about what it took: against a blur of 100 over the
    // window (300 points), 0.064 of it, and 0.66 at 300.
    let (one, _) = charged("tiny-blur", &tiny(1, 1.0, blur), 760.0, 640.0).unwrap();
    let (one_300, _) = charged("tiny-blur-300", &tiny(1, 3.0, blur), 760.0, 640.0).unwrap();
    assert!((0.019..0.03).contains(&one), "{one}");
    assert!((0.19..0.3).contains(&one_300), "{one_300}");
    // A blur of 100 over the window: 300 points and the rect's, as before.
    let window =
        "draw:push_blur(100) draw:rect(0, 0, frame.width, frame.height, '#ffffff') draw:pop()";
    let (full, _) = charged("full-blur", window, 760.0, 640.0).unwrap();
    assert!((0.30..0.305).contains(&full), "{full}");
}

/// Gemini's fifth review, item 7: what an open shadow's offset carries onto
/// the window from beside it is charged, clipped or not. A clip was met
/// with what can be seen alone, so a clip left of the window inside a
/// shadow moved 960 px right was nothing, and 2,000 circles in it (all of
/// them shown, moved onto the window) were charged nothing, and held
/// nothing off-screen; without the clip, nothing off-screen.
#[test]
fn what_a_shadow_moves_onto_the_window_is_charged() {
    let circles =
        |n: u32, x: f64| format!("for _ = 1, {n} do draw:circle({x}, 270, 500, '#ff0000') end");
    let moved = |inside: &str| {
        format!(
            "draw:scale(4, 4) draw:push_shadow({{ {{ x = 960, y = 0, blur = 0, color = '#000000' }} }}) \
             {inside} draw:pop()"
        )
    };
    let (w, h) = (3840.0, 2160.0);
    // Two circles: moved onto the window, clipped or not, they cost and
    // hold at least what they do drawn there.
    let straight = charged(
        "straight",
        &format!("draw:scale(4, 4) {}", circles(2, 480.0)),
        w,
        h,
    )
    .unwrap();
    let clipped = charged(
        "clipped",
        &moved(&format!(
            "draw:push_clip(-960, 0, 960, 540) {} draw:pop()",
            circles(2, -480.0)
        )),
        w,
        h,
    )
    .unwrap();
    let unclipped = charged("unclipped", &moved(&circles(2, -480.0)), w, h).unwrap();
    for (name, (cost, held)) in [("clipped", clipped), ("unclipped", unclipped)] {
        assert!(cost >= straight.0, "{name}: {cost} against {}", straight.0);
        assert!(
            held >= straight.1,
            "{name}: {held} bytes against {}",
            straight.1
        );
    }
    // Gemini's shape, 2,000 of them: refused.
    let e = charged(
        "hostile",
        &moved(&format!(
            "draw:push_clip(-960, 0, 960, 540) {} draw:pop()",
            circles(2000, -480.0)
        )),
        w,
        h,
    )
    .unwrap_err();
    assert!(e.contains("a frame that would"), "{e}");
}

/// Gemini's fifth review, item 10: a shadow's blur is charged at its blur
/// on screen. 8 shadows of 0.1 under a scale of 1,000 (100 on screen each)
/// over the window took 152 ms, and were charged as shadows of 0.1. (Here
/// 0.125 under 800: 100 exactly, within the blur cap with the scales.)
#[test]
fn a_shadows_blur_is_charged_on_screen() {
    let shadows = |scale: f64, blur: f64| {
        let side = |d: f64| d / scale;
        format!(
            "draw:scale({scale}, {scale}) for _ = 1, 8 do draw:push_shadow({{ {{ x = 0, y = 0, blur = {blur}, color = '#000000c0' }} }}) \
             draw:rect(0, 0, {}, {}, '#336699') draw:pop() end",
            side(760.0),
            side(640.0)
        )
    };
    let scaled = charged("scaled", &shadows(800.0, 0.125), 760.0, 640.0);
    let drawn = charged("drawn", &shadows(1.0, 100.0), 760.0, 640.0);
    // The same on screen: charged the same (or both refused alike).
    match (scaled, drawn) {
        (Ok((a, _)), Ok((b, _))) => assert!((a - b).abs() < 0.01, "{a} against {b}"),
        (Err(a), Err(b)) => assert_eq!(a, b),
        (a, b) => panic!("{a:?} against {b:?}"),
    }
    // And at least what they took (152 ms: 1.5 of a frame).
    let e = charged("dear", &shadows(800.0, 0.125), 760.0, 640.0).unwrap_err();
    assert!(e.contains("a frame that would cost"), "{e}");
}

/// Astra's ninth review, item 1: a `push_shadow`'s spread is drawn by
/// nothing (the app gives GTK a shadow of a colour, an offset and a blur),
/// and is charged as nothing. Round 8 grew each blurred shadow's surface by
/// it: twelve 1-px rects, each under a shadow blurred by 1 and spread by
/// 1,000, which 0.3 charged 86%, were past a frame, though they are the
/// same work as at a spread of 0.
#[test]
fn a_push_shadows_spread_is_charged_as_nothing() {
    let rects = |spread: u32| {
        format!(
            "for i = 0, 11 do draw:push_shadow({{ {{ x = 0, y = 0, blur = 1, spread = {spread}, color = '#000000' }} }}) \
             draw:rect(60 * i + 20, 50 * i + 20, 1, 1, '#ff0000') draw:pop() end"
        )
    };
    let spread = charged("spread", &rects(1000), 760.0, 640.0);
    let none = charged("no-spread", &rects(0), 760.0, 640.0).unwrap();
    assert_eq!(
        spread.map(|(c, h)| ((c * 1e6).round(), h)),
        Ok(((none.0 * 1e6).round(), none.1))
    );
    // A shadow 0.3 would draw with a spread is charged no more than 0.3
    // charged it: 71 + 0.87 × 30 over the rect grown by its reach (4 + 20 +
    // 90), 36.6 points, and the rect's 0.1.
    let (shadow, _) = charged(
        "spread-0.3",
        "draw:push_shadow({ { x = 2, y = 4, blur = 30, spread = 20, color = '#000000c0' } }) \
         draw:rect(100, 100, 200, 200, '#336699') draw:pop()",
        760.0,
        640.0,
    )
    .unwrap();
    assert!(shadow <= 0.0367, "{shadow}");
}

/// Astra's ninth review, item 3: a clip outside a shadow cuts the shadow,
/// not what is drawn in it. Under a clip over x 48 to 112, a rect at 28 to
/// 36 inside a shadow moved 32 px right shows at 60 to 68, in the clip; it
/// was met with the clip first, dropped, and the shadow charged nothing.
#[test]
fn a_clip_outside_a_shadow_cuts_the_shadow_not_what_it_moves() {
    let clipped = |inside: &str| format!("draw:push_clip(48, 0, 64, 640) {inside} draw:pop()");
    let moved = clipped(
        "draw:push_shadow({ { x = 32, y = 0, blur = 0, color = '#000000' } }) \
         for _ = 1, 50 do draw:circle(32, 320, 4, '#ff0000') end draw:pop()",
    );
    let straight = clipped("for _ = 1, 50 do draw:circle(64, 320, 4, '#ff0000') end");
    let (moved, held) = charged("moved", &moved, 760.0, 640.0).unwrap();
    let (straight, straight_held) = charged("straight", &straight, 760.0, 640.0).unwrap();
    assert!(
        moved >= straight && straight > 0.0,
        "{moved} against {straight}"
    );
    assert!(
        held >= straight_held && straight_held > 0.0,
        "{held} against {straight_held}"
    );
}

/// Astra's ninth review, item 4: how far a transform stretches is its
/// largest singular value, not its longer column. Under scale(12, 1) and a
/// turn of 45 degrees both columns are 8.5 long, the stretch 12: a blur of
/// 90 is 1,080 pixels on screen, and was held to the bound as 766.
#[test]
fn a_turned_stretch_is_as_long_as_its_longest_way() {
    let blur = |r: u32| {
        format!(
            "draw:push_clip(0, 0, 1, 1) draw:scale(12, 1) draw:rotate(45) draw:push_blur({r}) \
             draw:rect(0, 0, 0.01, 0.01, '#ffffff') draw:pop() draw:pop()"
        )
    };
    let e = charged("stretched", &blur(90), 3840.0, 2160.0).unwrap_err();
    assert!(
        e.contains("a blur of more than 1000 pixels on screen"),
        "{e}"
    );
    assert!(charged("stretched-80", &blur(80), 3840.0, 2160.0).is_ok());
}

/// Gemini's sixth review, item 5: a shadow reaches as far as its offset
/// moves what is drawn on the layer. Its reach was its offset's larger part
/// times the stretch: under a turn of 45 degrees the shift is larger by
/// √2, and by up to twice with a scale that isn't the same both ways
/// before the turn; what it moved onto the window from beyond was charged
/// nothing. Here 14,142 px right, both ways, onto a 3840 × 2160 window.
#[test]
fn a_turned_shadow_reaches_as_far_as_it_moves() {
    let circles =
        |n: u32, x: f64| format!("for _ = 1, {n} do draw:circle({x}, 1080, 1500, '#ff0000') end");
    let (w, h) = (3840.0, 2160.0);
    let straight = charged("turned-straight", &circles(2, 1920.0), w, h).unwrap();
    for (name, into, out) in [
        (
            "turned",
            "draw:rotate(45) draw:scale(10, 10)",
            "draw:scale(0.1, 0.1) draw:rotate(-45)",
        ),
        (
            "stretched",
            "draw:scale(10, 1) draw:rotate(45)",
            "draw:rotate(-45) draw:scale(0.1, 1)",
        ),
    ] {
        let moved = |n: u32| {
            format!(
                "{into} draw:push_shadow({{ {{ x = 1000, y = -1000, blur = 0, color = '#000000' }} }}) \
                 {out} {} draw:pop()",
                circles(n, -14142.0 + 1920.0)
            )
        };
        let (cost, held) = charged(name, &moved(2), w, h).unwrap();
        assert!(cost >= straight.0, "{name}: {cost} against {}", straight.0);
        assert!(held >= straight.1, "{name}: {held} against {}", straight.1);
        let e = charged(name, &moved(2000), w, h).unwrap_err();
        assert!(e.contains("a frame that would"), "{name}: {e}");
    }
}

/// Astra's ninth review, item 2: a preview tile is metered at its widget's
/// scale. Both preview paths took a density of 1, and on a screen of twice
/// the pixels a tile holds four times what it was counted: five circles
/// over a 96 × 56 tile hold 215,040 bytes at 1 as seen, and 860,160 at 2.
/// At 1, each circle (192 px across) is small enough for GL to keep its
/// whole mask, 4 × 195² bytes (round 23, Astra's tiles review 2): 760,500;
/// at 2, on a screen of any scale past 1 (fractional, rounded up), GL may
/// keep it too, counted as an atlas item, 4 × 259² (Astra's tiles review 3,
/// #2); at 3 (past 2, 384 px or more) GL draws each afresh, and it is as
/// seen.
#[test]
fn a_tile_is_metered_at_its_scale() {
    let (theme, _d) = load(
        "tile-density",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'a' } },
              preview = function(draw, frame, choice)
                  for _ = 1, 5 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end
              end } } }",
    );
    let option = &theme.def.options[0];
    let at = |density: f32| {
        theme
            .preview_at(option, "a", &Ctx::default(), density)
            .map(|_| theme.api().frame_offscreen())
            .map_err(|e| e.to_string())
    };
    assert_eq!(at(1.0), Ok(5.0 * 4.0 * 195.0 * 195.0));
    // At 3 it holds nine times as much as seen, and is drawn.
    assert_eq!(at(2.0), Ok(5.0 * 4.0 * 259.0 * 259.0));
    assert_eq!(at(3.0), Ok(1_935_360.0));
    // `preview` is a density of 1.
    assert!(theme.preview(option, "a", &Ctx::default()).is_ok());
}

/// Gemini's sixth review, item 6: what the software renderer holds while
/// it blurs, a surface of what is seen grown by the blur's reach and that
/// again, is counted toward what a frame holds off-screen: some 7 bytes a
/// device pixel of it, for each blur open at once (one after another, one
/// at a time). A tile's blur of 500 on screen over one pixel held some 15
/// MB, and was counted 68 KiB, within the tile's 512 KiB. It is counted
/// whole (a tile has no allowance of its own since round 23: what it holds
/// counts in Settings' pool).
#[test]
fn a_blurs_surface_is_held_while_it_is_blurred() {
    let (theme, _d) = load(
        "tile-blur",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'a' }, { id = 'b' } },
              preview = function(draw, frame, choice)
                  if choice == 'b' then draw:push_clip(0, 0, 1, 1) end
                  draw:scale(5, 5) draw:push_blur(100) draw:rect(0, 0, 0.2, 0.2, '#ffffff') draw:pop()
              end } } }",
    );
    for choice in ["a", "b"] {
        theme
            .preview(&theme.def.options[0], choice, &Ctx::default())
            .unwrap();
        let held = theme.api().frame_offscreen();
        assert!(held > f64::from(1u32 << 20), "{choice}: {held}");
    }
    // In a window, each in a clip of one pixel: 27 such blurs one after
    // another hold what one does, as the software renderer did; four inside
    // one another, four times that.
    let tiny = "draw:push_blur(100) draw:rect(0, 0, 0.2, 0.2, '#ffffff') draw:pop()";
    let (w, h) = (3840.0, 2160.0);
    let clipped =
        |inside: &str| format!("draw:push_clip(0, 0, 1, 1) draw:scale(5, 5) {inside} draw:pop()");
    let (_, one) = charged("one", &clipped(tiny), w, h).unwrap();
    let (_, many) = charged(
        "after-another",
        &clipped(&format!("for _ = 1, 27 do {tiny} end")),
        w,
        h,
    )
    .unwrap();
    let nested = clipped(&format!(
        "draw:push_blur(100) draw:push_blur(100) draw:push_blur(100) {tiny} \
         draw:pop() draw:pop() draw:pop()"
    ));
    let (_, inside) = charged("inside", &nested, w, h).unwrap();
    assert!((1.3e7..1.7e7).contains(&one), "{one}");
    assert_eq!(many, one);
    assert!(inside > 3.9 * one, "{inside} against {one}");
}

/// The surface charge holds its ratio to the renderer's time up to the
/// 1,000-px bound (round 9, measured for main's ruling on Astra's ninth
/// review's finding): the frame-cost probe on cairo, a 3840 × 2160 layer,
/// thread CPU of one render, blurs in a clip of one pixel unless said:
///
/// | Blur on screen | Real ms | Charged ms | Real / charged |
/// |---|---|---|---|
/// | 100 over the window (the calibration case) | 501 | 425 | 1.18 |
/// | 300, one | 27.8 | 22.5 | 1.24 |
/// | 500, one | 73.5 | 62.2 | 1.18 |
/// | 700, one | 142 | 122 | 1.17 |
/// | 1,000, one | 283 | 249 | 1.14 |
/// | 1,000, four one after another | 1,155 | 995 | 1.16 |
///
/// (Charged ms: 1,000 points are 100 ms.) Real over charged is read against
/// the calibration case's own, the machine's speed apart: up to 1,000 the
/// charge follows the surface as the time does. Each here is charged at
/// least 0.85 of its time, so read.
#[test]
fn a_large_blur_is_charged_as_the_renderer_takes_it() {
    let (w, h) = (3840.0, 2160.0);
    let calibration = "draw:push_blur(100) draw:rect(0, 0, frame.width, frame.height, \
         gmnb.linear({ angle = 30, colors = { '#336699cc', '#cc9933cc' } })) draw:pop()";
    let tiny = |n: u32| {
        format!(
            "draw:push_clip(0, 0, 1, 1) draw:scale(10, 10) for _ = 1, {n} do draw:push_blur(100) \
             draw:rect(0, 0, 0.1, 0.1, '#ff0000') draw:pop() end draw:pop()"
        )
    };
    let (base, _) = charged("calibration", calibration, w, h).unwrap();
    for (n, real) in [(1, 283.38), (4, 1155.36)] {
        let (cost, _) = charged("large", &tiny(n), w, h).unwrap();
        let against = (cost / base) / (real / 501.12);
        assert!(against >= 0.85, "{n} of 1,000 px: {against:.2} of its time");
    }
}

/// Astra's tenth review, item 1: a clip of nothing that can be seen lets
/// nothing through, however far a shadow inside it moves what is drawn. It
/// was kept as a box of nothing at the layer's origin, which a shadow's
/// reach inside it grew: a tile's clip wholly outside it, a shadow moving
/// 300 px inside that, and a circle of 150 there held 720,000 bytes by the
/// meter, past the tile's 512 KiB, and the whole tile was refused, its
/// swatch too. 0.3 charged it nothing.
#[test]
fn an_empty_clip_lets_nothing_through() {
    let (theme, _d) = load(
        "empty-clip",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'swatch' }, { id = 'clipped' } },
              preview = function(draw, frame, choice)
                  draw:rect(0, 0, frame.width, frame.height, '#336699')
                  if choice == 'clipped' then
                      draw:push_clip(400, 400, 10, 10)
                      draw:push_shadow({ { x = 300, y = 0, blur = 0, color = '#000000' } })
                      draw:circle(150, 150, 150, '#ff0000')
                      draw:pop()
                      draw:pop()
                  end
              end } } }",
    );
    let option = &theme.def.options[0];
    let at = |choice: &str| {
        theme
            .preview(option, choice, &Ctx::default())
            .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
            .map_err(|e| e.to_string())
    };
    let swatch = at("swatch").unwrap();
    assert_eq!(at("clipped"), Ok(swatch));
}

/// Gemini's seventh review, item 6, and Astra's eleventh, item 1: the reach
/// of 10^8 pixels is 0.3's, an op's own coordinates with the scales in
/// force; a glyph is not counted, as in 0.3 (Astra's fourteenth review,
/// item 2: counted by where the whole readout's glyphs are, from round 11,
/// one near the origin was refused for the others). Where the
/// translations in force have moved the origin doesn't count, as in 0.3:
/// counted, sign or no sign, it refused a rect moved one way and drawn the
/// other, at the origin; and drawn far off (a rect at 10^14 and 10^21
/// inside a shadow, one at 10^10 after 1,001 translates), the renderers
/// drew nothing there, on cairo and on GL, in a quarter of a second and no
/// more memory, and the meter charges nothing for it.
#[test]
fn the_reach_is_an_ops_own_coordinates_and_no_glyphs() {
    for (name, body) in [
        (
            "far-in-a-shadow",
            "draw:push_shadow({ { x = 0, y = 0, blur = 1, color = '#000000' } }) \
             draw:rect(0, 0, 10, 10, '#ffffff') draw:scale(1e7, 1e7) draw:translate(1e7, 1e7) \
             draw:rect(0, 0, 1, 1, '#ffffff') draw:pop()",
        ),
        (
            "far-by-translates",
            "for _ = 1, 1001 do draw:translate(1e7, 0) end draw:rect(0, 0, 1, 1, '#ffffff')",
        ),
        (
            "near",
            "draw:translate(1e6, 1e6) draw:scale(10, 10) draw:rect(-1e5, -1e5, 10, 10, '#ffffff')",
        ),
        (
            "back",
            "draw:scale(8192, 8192) draw:translate(8192, 0) draw:rect(-8192, 0, 1 / 128, 1 / 128, '#ffffff')",
        ),
    ] {
        let (t, _d) = background(name, "", body);
        assert!(run(&t).is_ok(), "{name}: {:?}", run(&t).err().map(message));
    }
    // A glyph under two scales of 10^7: drawn, as in 0.3.
    let (theme, _d) = load(
        "far-glyph",
        "return { api = 1, name = 'T', layers = { display = { draw = function(draw, frame)
            draw:scale(1e7, 1e7) draw:scale(1e7, 1e7)
            draw:glyph(frame.value.glyphs[1], '#ffffff')
        end } } }",
    );
    let now = glyphs(3, 100.0);
    let f = Frame {
        value: Some(DisplayValue {
            readout: 5,
            version: 1,
            text: "123",
            glyphs: &now,
            band: [0.0, 26.0, 400.0, 48.0],
            error: false,
            align_end: true,
            role: Role::Calculator,
            change: None,
            previous: None,
        }),
        ..frame()
    };
    let r = theme
        .draw(LayerKind::Display, &Ctx::default(), &f)
        .map_err(message);
    assert!(r.is_ok(), "glyph: {:?}", r.err());
}

/// Astra's eleventh review, item 2: a clip of no width is empty, turned or
/// not. Under a turn of 45 degrees its box was 28 px square, and a blur of
/// 100 inside it was charged a surface of some 557 KB, past a tile's 512
/// KiB: the tile, its swatch too, was refused, where 0.3 drew it.
#[test]
fn a_turned_clip_of_no_width_is_empty() {
    let (theme, _d) = load(
        "turned-empty-clip",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'swatch' }, { id = 'clipped' } },
              preview = function(draw, frame, choice)
                  draw:rect(0, 0, frame.width, frame.height, '#336699')
                  if choice == 'clipped' then
                      draw:translate(48, 28) draw:rotate(45)
                      draw:push_clip(0, -20, 0, 40)
                      draw:push_blur(100)
                      draw:rect(0, 0, 1, 1, '#ff0000')
                      draw:pop()
                      draw:pop()
                  end
              end } } }",
    );
    let option = &theme.def.options[0];
    let at = |choice: &str| {
        theme
            .preview(option, choice, &Ctx::default())
            .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
            .map_err(|e| e.to_string())
    };
    let swatch = at("swatch").unwrap();
    assert_eq!(at("clipped"), Ok(swatch));
}

/// Astra's eleventh review, item 2 (main's follow-up): a tile with one blur
/// of 100, over something small, the whole tile, or in a thin turned clip,
/// is drawn as 0.3 drew it, at its scale. The surface the software renderer
/// holds as it blurs (the tile grown by the blur's reach and that again,
/// 894 kB at a scale of 1) was past the tile's 512 KiB; the tile has 1 MiB.
#[test]
fn a_tile_with_one_blur_of_100_is_drawn() {
    let (theme, _d) = load(
        "tile-one-blur",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'small' }, { id = 'whole' }, { id = 'thin' } },
              preview = function(draw, frame, choice)
                  draw:rect(0, 0, frame.width, frame.height, '#336699')
                  if choice == 'thin' then
                      draw:translate(48, 28) draw:rotate(45) draw:push_clip(0, -20, 0.5, 40)
                  end
                  draw:push_blur(100)
                  if choice == 'whole' then
                      draw:rect(0, 0, frame.width, frame.height, '#ff0000')
                  else
                      draw:rect(10, 10, 10, 10, '#ff0000')
                  end
                  draw:pop()
                  if choice == 'thin' then draw:pop() end
              end } } }",
    );
    let option = &theme.def.options[0];
    for choice in ["small", "whole", "thin"] {
        for density in [1.0, 2.0] {
            let r = theme
                .preview_at(option, choice, &Ctx::default(), density)
                .map(|_| theme.api().frame_offscreen())
                .map_err(|e| e.to_string());
            assert!(r.is_ok(), "{choice} at {density}: {r:?}");
        }
    }
}

/// Gemini's eighth review, item 5: a blend passes on what was drawn in it
/// to the levels around it, though it is charged for all that can be seen.
/// As in 0.3 it passed on all that can be seen: a clip just off the window
/// around it, or a shadow's offset outside it, then left nothing of it,
/// and the blurs and shadows around it were charged nothing, though they
/// blur and move what was drawn onto the window.
#[test]
fn a_blend_passes_on_what_was_drawn_in_it() {
    let blend = |x: f64, w: f64| {
        format!(
            "draw:push_blend('screen') draw:rect({x}, 0, {w}, 640, '#336699') draw:pop() \
             draw:rect({x}, 0, {w}, 640, '#993366') draw:pop()"
        )
    };
    // A blur of 1,000 on screen around a clip of one pixel, off the window
    // or on it, and a blend in the clip.
    let blurred = |x: f64| {
        format!(
            "draw:scale(10, 10) draw:push_blur(100) draw:push_clip({x}, 0, 1, 1) {} draw:pop() draw:pop()",
            blend(x, 1.0)
        )
    };
    let (w, h) = (3840.0, 2160.0);
    let (off, _) = charged("blend-off", &blurred(-10.0), w, h).unwrap();
    let (on, _) = charged("blend-on", &blurred(5.0), w, h).unwrap();
    assert!(off >= 0.5 * on && on > 0.1, "{off} against {on}");
    // Eight shadows moved 1,200 px, blurred by 100, around a blend beside
    // the window: what they move onto it costs as on it.
    let shadows = |dx: f64| {
        let list: Vec<String> = (0..8)
            .map(|_| format!("{{ x = {dx}, y = 0, blur = 100, color = '#00000060' }}"))
            .collect();
        format!(
            "draw:push_shadow({{ {} }}) {} draw:pop()",
            list.join(", "),
            blend(-dx, 760.0)
        )
    };
    let moved = charged("blend-moved", &shadows(1200.0), 760.0, 640.0);
    let still = charged("blend-still", &shadows(0.0), 760.0, 640.0);
    match (moved, still) {
        (Err(a), Err(_)) => assert!(a.contains("a frame that would"), "{a}"),
        (Ok((a, _)), Ok((b, _))) => assert!(a >= 0.9 * b, "{a} against {b}"),
        (a, b) => panic!("{a:?} against {b:?}"),
    }
    // A blend on the window costs what it did: 48 points over it, and its
    // two rects'.
    let (plain, _) = charged("blend-plain", &blend(0.0, 760.0), 760.0, 640.0).unwrap();
    assert!((plain - 0.0506).abs() < 1e-4, "{plain}");
}

/// The meter's matrix test (`meter_matrix.rs`): a shadow reaches only the
/// way its offset moves what is drawn (and by its blur's reach every way).
/// It reached as far every way: a square in the middle of the window, a
/// shadow moving its copy 600 px to the right, a blur of 100 around it and
/// such a shadow around that was refused at 109% of the allowance; and a
/// square above the window, its copy moved along above it, was charged
/// for a box reaching 600 px down into it.
#[test]
fn a_shadow_reaches_only_the_way_it_moves() {
    let shadow = "draw:push_shadow({ { x = 600, y = 0, blur = 20, color = '#00000080' } })";
    let nested = format!(
        "{shadow} draw:push_blur(100) {shadow} draw:rect(378, 318, 4, 4, '#ff0000') \
         draw:pop() draw:pop() draw:pop()"
    );
    let (cost, _) = charged("shadow-nested", &nested, 760.0, 640.0).unwrap();
    assert!(cost < 0.5, "{cost}");
    let above = |square: &str| {
        charged(
            "shadow-above",
            &format!("draw:push_blur(10) {shadow} {square} draw:pop() draw:pop()"),
            760.0,
            640.0,
        )
        .unwrap()
    };
    let (with, without) = (above("draw:rect(100, -200, 4, 4, '#ff0000')"), above(""));
    assert_eq!(with, without);
}

/// Astra's twelfth review, item 1: what replay skips (a shape of no size as
/// written) costs nothing, however a turn would box its corners. A rect of
/// no width turned under two blurs of 100 was a box of 14 px, and both
/// blurs' surfaces were charged for it, past a tile's 1 MiB: the preview,
/// its black too, was refused, where 0.3 drew it.
#[test]
fn what_replay_skips_costs_nothing() {
    let (theme, _d) = load(
        "skipped-shape",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'swatch' }, { id = 'zero' } },
              preview = function(draw, frame, choice)
                  draw:rect(0, 0, 96, 56, '#000000')
                  draw:push_blur(100) draw:push_blur(100)
                  draw:translate(48, 20) draw:rotate(45)
                  if choice == 'zero' then draw:rect(0, 0, 0, 20, '#ffffff') end
                  draw:pop() draw:pop()
              end } } }",
    );
    let option = &theme.def.options[0];
    let at = |choice: &str| {
        theme
            .preview_at(option, choice, &Ctx::default(), 1.0)
            .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
            .map_err(|e| e.to_string())
    };
    let swatch = at("swatch");
    assert!(swatch.is_ok(), "{swatch:?}");
    assert_eq!(at("zero"), swatch);
    // Each kind replay skips, turned under a blur on the window: as if not
    // drawn.
    let skipped = [
        "draw:rect(0, 0, 0, 20, '#fff')",
        "draw:rect(0, 0, 20, 0, '#fff')",
        "draw:rect(0, 0, -5, 20, '#fff')",
        "draw:rounded_rect(0, 0, 0, 20, 4, '#fff')",
        "draw:circle(0, 0, 0, '#fff')",
        "draw:border(0, 0, 0, 20, 2, 2, '#fff')",
        "draw:border(0, 0, 20, 20, 2, 0, '#fff')",
        "draw:shadow(0, 0, 0, 20, 2, { blur = 10, color = '#000' })",
        "draw:text('', 0, 0, { size = 20 }, '#fff')",
        "draw:fill(gmnb.path():move_to(0, 0):line_to(20, 0), gmnb.linear({ from = { 0, 0 }, to = { 20, 0 }, colors = { '#fff', '#000' } }))",
        "draw:fill(gmnb.path():move_to(0, 0):line_to(20, 0), '#fff')",
    ];
    for shape in skipped {
        let body = |s: &str| {
            format!("draw:push_blur(100) draw:translate(380, 320) draw:rotate(30) {s} draw:pop()")
        };
        assert_eq!(
            charged("skipped", &body(shape), 760.0, 640.0),
            charged("skipped", &body(""), 760.0, 640.0),
            "{shape}"
        );
    }
}

/// Astra's fourteenth review, items 1 and 3, and its sweep of every kind's
/// box against GTK's (`replay.rs` against GTK 4.24's nodes): what GTK draws
/// nothing of costs nothing. Under two blurs of 100 in a Settings tile, a
/// module's picture not yet taken (0 x 0: replay makes no texture of it), a
/// border beside a clip (drawn inside its box; it was grown by its width),
/// box shadows (an inset one inside its box; an outset one where its offset
/// carries it, not every way), an SVG half disc (its box GTK's, not twice
/// its radius round its ends), a rect of a colour of no alpha (replay skips
/// it), arcs of no radius or whose ends meet (a line, nothing), and a
/// stroke of a circle of no radius (replay leaves it out) were charged,
/// both blurs' surfaces past the tile's 1 MiB, and the whole preview, the
/// swatch outside the blurs too, was refused.
#[test]
fn what_gtk_draws_nothing_of_costs_nothing_in_a_tile() {
    let gradient =
        "gmnb.linear({ from = { 0, 0 }, to = { 96, 0 }, colors = { '#ffffff', '#000000' } })";
    let beside = |s: &str| format!("draw:push_clip(0, 0, 40, 56) {s} draw:pop()");
    let cases = [
        (
            "an untaken module picture",
            "draw:image(picture, 0, 0, 96, 56)".to_string(),
        ),
        (
            "an untaken module picture tiled",
            "draw:tile(picture, 0, 0, 96, 56)".to_string(),
        ),
        (
            "a border beside a clip",
            beside("draw:border(41, 10, 30, 30, 0, 8, '#ffffff')"),
        ),
        (
            "an inset shadow beside a clip",
            beside(
                "draw:shadow(41, 10, 30, 30, 0, { inset = true, x = 4, y = 0, blur = 4, spread = 2, color = '#000000' })",
            ),
        ),
        (
            "an outset shadow moved from a clip",
            beside("draw:shadow(41, 10, 30, 30, 0, { x = 30, y = 0, color = '#000000' })"),
        ),
        (
            "an SVG half disc beside a clip",
            beside("draw:fill(gmnb.svg_path('M41 30 A15 15 0 0 1 71 30 Z'), '#ffffff')"),
        ),
        (
            "a transparent rect",
            "draw:rect(0, 0, 96, 56, '#ffffff00')".to_string(),
        ),
        (
            "a transparent rounded rect",
            "draw:rounded_rect(0, 0, 96, 56, 8, '#ffffff00')".to_string(),
        ),
        (
            "an SVG arc of no radius",
            format!("draw:fill(gmnb.svg_path('M10 30 A0 20 0 0 1 80 30'), {gradient})"),
        ),
        (
            "an SVG arc whose ends meet",
            format!("draw:fill(gmnb.svg_path('M10 30 A20 20 0 0 1 10 30'), {gradient})"),
        ),
        (
            "a stroke of a circle of no radius",
            "draw:stroke(gmnb.path():circle(48, 28, 0), { width = 4 }, '#ffffff')".to_string(),
        ),
    ];
    // A theme of its own for each (three refusals switch a hook off).
    let at = |body: &str, choice: &str| {
        let d = dir("gtk-draws-nothing");
        std::fs::write(
            d.0.join("paint.wasm"),
            wat::parse_str("(module (memory (export \"memory\") 1))").unwrap(),
        )
        .unwrap();
        std::fs::write(
            d.0.join("theme.luau"),
            format!(
                "local paint = gmnb.module('paint.wasm')
local picture = paint:picture()
return {{ api = 1, name = 'T', options = {{
    {{ id = 'p', type = 'choice', choices = {{ {{ id = 'swatch' }}, {{ id = 'shape' }} }},
      preview = function(draw, frame, choice)
          draw:rect(0, 0, 96, 56, '#000000')
          draw:push_blur(100) draw:push_blur(100)
          if choice == 'shape' then {body} end
          draw:pop() draw:pop()
      end }} }} }}"
            ),
        )
        .unwrap();
        let theme = Theme::load_ready(Source::folder("t", &d.0), patient()).unwrap();
        theme
            .preview_at(&theme.def.options[0], choice, &Ctx::default(), 1.0)
            .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
            .map_err(|e| e.to_string())
    };
    let swatch = at("", "swatch");
    assert!(swatch.is_ok(), "{swatch:?}");
    // GTK draws nothing of each; those beside a clip (a clip that meets
    // nothing) are drawn and hold, and are charged, what GTK allocates for
    // its node of no size, a line where the two would meet, which both blurs
    // around it make their surfaces for (1.5 MB: round 22, the reversed
    // ruling; a tile has no allowance of its own since round 23); the others
    // cost what the swatch alone does.
    let wrong: Vec<String> = cases
        .iter()
        .map(|(name, body)| (name, at(body, "shape")))
        .filter(|(name, got)| {
            if name.contains("clip") {
                // (Drawn, its blurs' surfaces held and charged.)
                !matches!((got, &swatch), (Ok((cost, held)), Ok((swatch_cost, _)))
                    if *held > 0.0 && cost > swatch_cost)
            } else {
                *got != swatch
            }
        })
        .map(|(name, got)| format!("{name}: {got:?}"))
        .collect();
    assert!(
        wrong.is_empty(),
        "the swatch alone {swatch:?}:\n{}",
        wrong.join("\n")
    );
}

/// Astra's twenty-first diff review, #5: an opacity of 0 was charged what
/// it holds off-screen though GTK makes a node of no colour in its place
/// (no surface, no copies): 28 of them, each over two 1 x 56 rects beside
/// the tile, were 1,053,696 bytes, past the 1 MiB a 96 x 56 Settings tile
/// may hold, and refused. They hold nothing, in a clip and turned too; in
/// each effect (whose own surface GTK makes for the node of no colour as
/// for any), one holds less than the same at 0.5.
#[test]
fn an_opacity_of_0_holds_nothing_in_a_tile() {
    let group = |alpha: &str, around: (&str, &str)| {
        format!(
            "{} draw:push_opacity({alpha}) draw:rect(-10, 0, 1, 56, '#ffffff') \
             draw:rect(110, 0, 1, 56, '#ffffff') draw:pop() {} ",
            around.0, around.1
        )
    };
    let at = |body: &str| {
        let d = dir("opacity-0-tile");
        std::fs::write(
            d.0.join("theme.luau"),
            format!(
                "return {{ api = 1, name = 'T', options = {{
    {{ id = 'p', type = 'choice', choices = {{ {{ id = 'a' }} }},
      preview = function(draw, frame, choice) {body} end }} }} }}"
            ),
        )
        .unwrap();
        let theme = Theme::load_ready(Source::folder("t", &d.0), patient()).unwrap();
        theme
            .preview_at(&theme.def.options[0], "a", &Ctx::default(), 1.0)
            .map(|_| theme.api().frame_offscreen())
            .map_err(|e| e.to_string())
    };
    for around in [
        ("", ""),
        ("draw:push_clip(-20, 0, 140, 56)", "draw:pop()"),
        (
            "draw:save() draw:translate(48, 28) draw:rotate(30)",
            "draw:restore()",
        ),
    ] {
        assert_eq!(at(&group("0", around).repeat(28)), Ok(0.0), "{around:?}");
    }
    for around in [
        ("draw:push_blur(2)", "draw:pop()"),
        (
            "draw:push_shadow({ { x = 1, y = 1, blur = 2, color = '#00000080' } })",
            "draw:pop()",
        ),
        ("draw:push_blend('screen') draw:pop()", "draw:pop()"),
        (
            "draw:push_mask('alpha') draw:rect(0, 0, 96, 56, '#ffffff') draw:pop()",
            "draw:pop()",
        ),
    ] {
        let (none, half) = (at(&group("0", around)), at(&group("0.5", around)));
        assert!(
            matches!((&none, &half), (Ok(n), Ok(h)) if n < h),
            "{around:?}: {none:?} {half:?}"
        );
    }
}

/// Gemini's fifteenth review: a path's lines with no move before them start
/// at the origin, as GTK draws them, and a gradient fill of them is charged
/// for the triangle GTK fills. Boxed without the origin (a flat line), 200
/// blurs of 100 around it were charged nothing and held nothing, and GTK
/// took 7 s; 16 of them in a 96 x 56 Settings tile were drawn. Now they are
/// charged as the same fill with its move: past what a tile may cost.
#[test]
fn a_fill_with_no_move_is_charged_from_the_origin() {
    let fill = |path: &str| {
        format!(
            "draw:fill({path}, gmnb.linear({{ from = {{ 0, 0 }}, to = {{ 96, 0 }}, colors = {{ '#ffffff', '#000000' }} }}))"
        )
    };
    let tile = |path: &str| {
        let (theme, _d) = load(
            "no-move",
            &format!(
                "return {{ api = 1, name = 'T', options = {{
                    {{ id = 'p', type = 'choice', choices = {{ {{ id = 'a' }} }},
                      preview = function(draw, frame, choice)
                          for _ = 1, 16 do draw:push_blur(100) end
                          {}
                          for _ = 1, 16 do draw:pop() end
                      end }} }} }}",
                fill(path)
            ),
        );
        let option = &theme.def.options[0];
        theme
            .preview_at(option, "a", &Ctx::default(), 1.0)
            .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
            .map_err(|e| e.to_string())
    };
    let without = "gmnb.path():line_to(96, 56):line_to(0, 56):close()";
    let with = "gmnb.path():move_to(0, 0):line_to(96, 56):line_to(0, 56):close()";
    let (a, b) = (tile(without), tile(with));
    assert_eq!(a, b, "the same fill, with its move and without");
    // (Refused for what drawing them costs; a tile has no off-screen
    // allowance of its own since round 23.)
    assert!(
        a.as_ref().is_err_and(|e| e.contains("cost")),
        "16 blurs of 100 over a 96 x 56 triangle: {a:?}"
    );
    // On the window too, with no blur: charged as with its move (it was
    // charged nothing, a shape of no area).
    let window = |path: &str| charged("no-move", &fill(path), 760.0, 640.0);
    let (without, with) = (
        "gmnb.path():line_to(760, 640):line_to(0, 640):close()",
        "gmnb.path():move_to(0, 0):line_to(760, 640):line_to(0, 640):close()",
    );
    assert_eq!(window(without), window(with));
    assert!(window(without).is_ok_and(|(cost, _)| cost > 0.0));
}

/// What `body` costs drawn in a clip at `clip` (`x, y, w, h`), beside what
/// it costs in one far off the window: what is charged whatever is seen (a
/// path's strain, a text's font) is in both.
fn seen_in(name: &str, clip: &str, body: &str) -> (f64, f64) {
    let at = |clip: &str| {
        charged(
            name,
            &format!("draw:push_clip({clip}) {body} draw:pop()"),
            400.0,
            300.0,
        )
        .unwrap()
        .0
    };
    (at(clip), at("5000, 5000, 30, 30"))
}

/// The sweep of Astra's fourteenth review (its Low: multi-line text in the
/// meter one line tall, as in 0.3): a text's box counts its lines, as Pango
/// lays them out (line feeds, carriage returns, the separators), so what
/// its later lines draw in a clip below the first is charged. It was not.
#[test]
fn a_texts_later_lines_are_charged() {
    let seen = |t: &str| {
        seen_in(
            "text-lines",
            "0, 30, 400, 30",
            &format!("draw:text('{t}', 0, 0, {{ size = 10 }}, '#ffffff')"),
        )
    };
    // One line: nothing of it reaches the clip, as before.
    let (near, far) = seen("a");
    assert_eq!(near, far);
    for lines in [
        "a\\nb\\nc\\nd\\ne\\nf",
        "a\\rb\\rc\\rd\\re\\rf",
        "a\\r\\nb\\r\\nc\\r\\nd\\r\\ne\\r\\nf",
    ] {
        let (near, far) = seen(lines);
        assert!(near > far, "{lines}: {near} <= {far}");
    }
}

/// The sweep of Astra's fourteenth review: a stroke's box is GTK's where
/// that is no further than its ink. A sharp mitre's tip past the stroke's
/// width (a V of 40°: its tip 29.2 px from its corner, at a width of 20) is
/// drawn, and charged in a clip there; it was charged nothing. A V past
/// GTK's mitre limit is bevelled, and a round join reaches less: nothing
/// there. A rectangle's stroke reaches half its width, as GTK's box has
/// it: it was charged in a clip beyond that.
#[test]
fn a_strokes_box_reaches_its_sharpest_mitre_and_no_further_than_gtks() {
    let v = |half: f64| {
        let x = 100.0 * half.to_radians().tan();
        format!(
            "gmnb.path():move_to(0, 150):line_to({x}, 50):line_to({}, 150)",
            2.0 * x
        )
    };
    let stroke = |path: &str, join: &str| {
        seen_in(
            "mitre",
            "20, 22, 30, 6",
            &format!("draw:stroke({path}, {{ width = 20{join} }}, '#ffffff')"),
        )
    };
    let (near, far) = stroke(&v(20.0), "");
    assert!(near > far, "the mitre's tip: {near} <= {far}");
    for (what, path, join) in [
        ("round", v(20.0), ", join = 'round'"),
        ("bevelled", v(20.0), ", join = 'bevel'"),
        ("past the limit", v(10.0), ""),
    ] {
        let (near, far) = stroke(&path, join);
        assert_eq!(near, far, "{what}");
    }
    // A rectangle's stroke of 20 reaches 10 px past it; the clip is 15 to
    // 30 px to its left.
    let (near, far) = seen_in(
        "stroked-rect",
        "70, 100, 15, 50",
        "draw:stroke(gmnb.path():rect(100, 100, 50, 50), { width = 20 }, '#ffffff')",
    );
    assert_eq!(near, far);
}

/// The sweep of Astra's fourteenth review: an outset box shadow reaches as
/// far as GTK's blur does (`gsk_cairo_blur_compute_pixels` of half its
/// blur, rounded up: 28 px for a blur of 20), past its box moved by its
/// offset; it is charged in a clip there, and not on the side its offset
/// moves it from.
#[test]
fn an_outset_shadow_reaches_as_far_as_gtks_blur_and_only_where_it_is_moved() {
    let blurred =
        "draw:shadow(100, 100, 20, 20, 0, { x = 0, y = 0, blur = 20, color = '#000000' })";
    // 21 to 27 px past its right side: within GTK's 28.
    let (near, far) = seen_in("outset", "141, 100, 6, 20", blurred);
    assert!(near > far, "{near} <= {far}");
    // Moved 30 px right, with no blur: nothing to its left, some to the
    // right of its box.
    let moved = "draw:shadow(100, 100, 20, 20, 0, { x = 30, y = 0, color = '#000000' })";
    let (near, far) = seen_in("outset", "70, 100, 25, 20", moved);
    assert_eq!(near, far);
    let (near, far) = seen_in("outset", "145, 100, 5, 20", moved);
    assert!(near > far, "{near} <= {far}");
}

/// Gemini's ninth review: a blend in a clip off the window, a blur or a
/// shadow around carrying it on, is charged its weight over what it
/// reaches. It was charged over what can be seen through the clip:
/// nothing, and 600 blends there cost what their rects did (41%).
#[test]
fn a_blend_carried_onto_the_window_is_charged() {
    let blends = |open: &str, x: f64, w: f64, n: u32| {
        format!(
            "{open} draw:push_clip({x}, 0, {w}, 640) for _ = 1, {n} do \
             draw:push_blend('hue') draw:rect({x}, 0, {w}, 640, '#336699') draw:pop() \
             draw:rect({x}, 0, {w}, 640, '#993366') draw:pop() end draw:pop() draw:pop()"
        )
    };
    for (name, body) in [
        (
            "blend-blur",
            blends("draw:push_blur(100)", -140.0, 140.0, 600),
        ),
        (
            "blend-shadow",
            blends(
                "draw:push_shadow({ { x = 760, y = 0, color = '#00000080' } })",
                -760.0,
                760.0,
                10,
            ),
        ),
    ] {
        let e = charged(name, &body, 760.0, 640.0).unwrap_err();
        assert!(e.contains("a frame that would cost"), "{name}: {e}");
    }
    // A blend on the window costs what it did, its rects past the window's
    // edges inside a blur or a shadow too: its weight over the window.
    let rects =
        "draw:rect(-200, -200, 1160, 1040, '#336699') draw:rect(-200, -200, 1160, 1040, '#993366')";
    let blend = "draw:push_blend('hue') draw:rect(-200, -200, 1160, 1040, '#336699') draw:pop() \
                 draw:rect(-200, -200, 1160, 1040, '#993366') draw:pop()";
    let weight = |open: &str| {
        let cost = |inner: &str| {
            let body = format!(
                "{open} {inner} {}",
                if open.is_empty() { "" } else { "draw:pop()" }
            );
            charged("blend-weight", &body, 760.0, 640.0).unwrap().0
        };
        cost(blend) - cost(rects)
    };
    let plain = weight("");
    // (Inside a shadow, once: what a single level holds is charged once,
    // round 19; inside one nested in another, twice: Cairo draws what the
    // inner one holds once for its shadow and once itself, 18-C2.)
    let shadow = "draw:push_shadow({ { x = 50, y = 0, blur = 20, color = '#00000080' } })";
    let nested = format!("{shadow} {shadow}");
    let nested_open = |inner: &str| format!("{nested} {inner} draw:pop() draw:pop()");
    for (open, times) in [("draw:push_blur(100)", 1.0), (shadow, 1.0)] {
        assert!(
            (weight(open) - times * plain).abs() < 1e-9,
            "{open}: {} against {plain}",
            weight(open)
        );
    }
    let nested_weight = {
        let cost = |inner: &str| {
            charged("blend-weight", &nested_open(inner), 760.0, 640.0)
                .unwrap()
                .0
        };
        cost(blend) - cost(rects)
    };
    assert!(
        (nested_weight - 2.0 * plain).abs() < 1e-9,
        "nested: {nested_weight} against {plain}"
    );
}

/// Astra's thirteenth review, item 1: an SVG path's box is what it draws,
/// not where the pen was before its first moveto. `M10 20 H30` was a box
/// from the origin, 30 x 20, where GTK sees a flat line and skips the
/// gradient fill of it; inside two blurs of 100 in a tile, its surfaces were
/// past the tile's 1 MiB, and the tile, its swatch too, was refused.
#[test]
fn an_svg_paths_box_is_what_it_draws() {
    let (theme, _d) = load(
        "svg-flat",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'swatch' }, { id = 'flat' } },
              preview = function(draw, frame, choice)
                  draw:rect(0, 0, 96, 56, '#000000')
                  draw:push_blur(100) draw:push_blur(100)
                  if choice == 'flat' then
                      draw:fill(gmnb.svg_path('M10 20 H30'), gmnb.linear({
                          from = { 0, 0 }, to = { 30, 0 }, colors = { '#ffffff', '#000000' } }))
                  end
                  draw:pop() draw:pop()
              end } } }",
    );
    let option = &theme.def.options[0];
    let at = |choice: &str| {
        theme
            .preview_at(option, choice, &Ctx::default(), 1.0)
            .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
            .map_err(|e| e.to_string())
    };
    let swatch = at("swatch");
    assert!(swatch.is_ok(), "{swatch:?}");
    assert_eq!(at("flat"), swatch);
    // Its box: its points, a moveto's further pairs (linetos) and a lone
    // moveto's point too, as a path made by `move_to` has it.
    for (d, b) in [
        ("M10 20 H30", [10.0, 20.0, 30.0, 20.0]),
        ("M10 20 M40 50 L60 70", [10.0, 20.0, 60.0, 70.0]),
        ("M10 20 30 40", [10.0, 20.0, 30.0, 40.0]),
        ("M10 20", [10.0, 20.0, 10.0, 20.0]),
        ("M10 20 Z", [10.0, 20.0, 10.0, 20.0]),
    ] {
        let path = gmnb_theme::path::Path {
            segments: vec![Segment::Svg(d.into())],
        };
        assert_eq!(gmnb_theme::path::bounds(&path), Some(b), "{d}");
    }
    // A round-capped stroke of a lone moveto (a dot) is charged as one of
    // `move_to`'s.
    let dot = |path: &str| {
        charged(
            "svg-dot",
            &format!("draw:stroke({path}, {{ width = 40, cap = 'round' }}, '#fff')"),
            760.0,
            640.0,
        )
        .unwrap()
    };
    let built = dot("gmnb.path():move_to(380, 320):close()");
    assert!(built.0 > 0.0);
    assert_eq!(dot("gmnb.svg_path('M380 320 Z')"), built);
}

/// Astra's thirteenth review, item 4: text of no characters is laid out by
/// nothing, so its font costs nothing. 31 of them at sizes of their own
/// were charged 23 fonts past the free ones, and the frame was refused.
/// What text is measured in is charged as before.
#[test]
fn text_of_no_characters_costs_no_font() {
    let texts = |call: &str| format!("for i = 1, 31 do {call} end draw:rect(0, 0, 10, 10, '#fff')");
    let empty = texts("draw:text('', 0, 0, { size = 10 + i }, '#fff')");
    let (cost, _) = charged("empty-text", &empty, 760.0, 640.0).unwrap();
    let (rect, _) = charged("empty-text-none", &texts(""), 760.0, 640.0).unwrap();
    assert_eq!(cost, rect);
    let measured = texts("draw:text_size('', { size = 10 + i })");
    let e = charged("empty-measured", &measured, 760.0, 640.0).unwrap_err();
    assert!(e.contains("a frame that would cost"), "{e}");
}

/// The meter's fuzz against GTK (round 15): a mask whose mask part hands
/// GTK nothing (nothing at all, a rect of no alpha, a border of no width,
/// a blur around nothing) is no node in GTK, whatever its source draws
/// (`gtk_snapshot_collect_mask_source`, GTK 4.24), but an inverted alpha
/// one, which is its source as it is. The meter charged the source and
/// what its blurs hold, and the mask's own two surfaces: 58 of 20,300
/// random frames, up to 205 kB held of nothing drawn.
#[test]
fn a_mask_of_nothing_draws_nothing() {
    let source = "draw:push_blur(30) draw:rect(0, 0, 400, 300, '#ff0000') draw:pop()";
    let masked = |mode: &str, mask: &str| {
        charged(
            "mask-of-nothing",
            &format!("draw:push_mask('{mode}') {mask} draw:pop() {source} draw:pop()"),
            400.0,
            300.0,
        )
        .unwrap()
    };
    let nothing = [
        "",
        "draw:rect(0, 0, 400, 300, '#ff000000')",
        "draw:border(0, 0, 400, 300, 0, 0, '#ffffff')",
        "draw:push_blur(10) draw:pop()",
        "draw:push_opacity(0.5) draw:circle(10, 10, 0, '#ffffff') draw:pop()",
    ];
    let empty = charged("mask-of-nothing", "", 400.0, 300.0).unwrap();
    for mode in ["alpha", "luminance", "inverted-luminance"] {
        for mask in nothing {
            assert_eq!(masked(mode, mask), empty, "{mode}: {mask:?}");
        }
        // A mask of something: its source is drawn through it.
        let some = masked(mode, "draw:rect(0, 0, 10, 10, '#ffffff')");
        assert!(some.0 > 0.0 && some.1 > 0.0, "{mode}: {some:?}");
    }
    // Inverted alpha: the source as it is, with no mask.
    let plain = charged("mask-of-nothing", source, 400.0, 300.0).unwrap();
    assert!(plain.0 > 0.0 && plain.1 > 0.0, "{plain:?}");
    for mask in nothing {
        assert_eq!(masked("inverted-alpha", mask), plain, "{mask:?}");
    }
}

/// The meter's fuzz against GTK (round 15): a circle whose box GTK's floats
/// hold no width of where it is (a radius of 0.001 at x = 99,999, where a
/// float's step is 0.008) is no node in GTK, in a colour or a gradient
/// (`the_meters_boxes_are_gtks` in the app; GTK fills it in its own
/// coordinates, whatever the transform): it costs nothing. Moved onto the
/// window, it was charged as the box of 0.002 px it is in doubles, and
/// inside blurs of 100 their surfaces round it. (One of a radius of 1e-40
/// is no box in doubles either.)
#[test]
fn a_circle_gtk_boxes_to_nothing_costs_nothing() {
    let blurred = |n: usize, body: &str| {
        charged(
            "vanishing-circle",
            &format!(
                "draw:translate(-99800, 0) for _ = 1, {n} do draw:push_blur(100) end {body} for _ = 1, {n} do draw:pop() end"
            ),
            400.0,
            300.0,
        )
    };
    let gradient =
        "gmnb.linear({ from = { 0, 0 }, to = { 10, 0 }, colors = { '#ffffff', '#000000' } })";
    for n in [0, 4] {
        let nothing = blurred(n, "");
        assert!(nothing.is_ok(), "{nothing:?}");
        for (x, y, r) in [(99_999.0, 150.0, 0.001), (99_901.123_78, 77.460144, 1e-40)] {
            for paint in ["'#ffffff'", gradient] {
                let circle = format!("draw:circle({x}, {y}, {r}, {paint})");
                assert_eq!(blurred(n, &circle), nothing, "{n} blurs: {circle}");
            }
        }
    }
    // One GTK draws: charged.
    let (nothing, drawn) = (
        blurred(4, "").unwrap(),
        blurred(4, "draw:circle(99999, 150, 0.1, '#ffffff')").unwrap(),
    );
    assert!(drawn.0 > nothing.0 && drawn.1 > nothing.1, "{drawn:?}");
}
/// R-A (round 15's fuzz) and round 19 (the owner's decision): GTK 4.24's
/// `gtk_snapshot_push_blur` takes the transform of the state it read before
/// its check pushed a frame of it, so under a turn, a mirror or an uneven
/// scale (with nothing drawn since they came) what was drawn in the blur was
/// transformed twice, in Cairo, GL (llvmpipe) and Vulkan (lavapipe) alike.
/// Replay now pushes GTK's own frame before each blur, so a blur is drawn
/// once, where it's meant, and the meter charges it there: under
/// `rotate(180)` about the origin a blur over a 1920 x 1080 window's rect is
/// off the window and charged as nothing; about the window's middle it is on
/// it, charged as unturned, and 50 of them are refused, as unturned.
#[test]
fn a_turned_blur_is_charged_where_it_is_meant() {
    let group = |turn: &str| {
        format!(
            "draw:save() {turn} draw:push_blur(10) draw:rect(20, 20, 1880, 1040, '#ff880008') draw:pop() draw:restore()"
        )
    };
    let frame =
        |turn: &str, n: usize| charged("turned-blur", &group(turn).repeat(n), 1920.0, 1080.0);
    let plain = frame("", 1).unwrap();
    // (As near as the floats of its places, composed, leave it.)
    let near = |a: (f64, f64), b: (f64, f64)| {
        (a.0 - b.0).abs() <= 1e-6 * b.0.abs() && (a.1 - b.1).abs() <= 1e-6 * b.1.abs()
    };
    // Off the window, where it's meant.
    let away = frame("draw:rotate(180)", 1).unwrap();
    assert!(plain.0 > 0.0 && plain.1 > 0.0, "{plain:?}");
    assert!(
        away.0 < 1e-3 * plain.0 && away.1 < 1e-3 * plain.1,
        "{away:?} {plain:?}"
    );
    // On it: a turn about the middle, a mirror and an uneven scale's.
    for turn in [
        "draw:translate(1920, 1080) draw:rotate(180)",
        "draw:scale(-1, 1) draw:translate(-1920, 0)",
        "draw:scale(1, -1) draw:translate(0, -1080)",
    ] {
        let turned = frame(turn, 1).unwrap();
        assert!(near(turned, plain), "{turn}: {turned:?} {plain:?}");
    }
    // Fifty: refused, as unturned.
    let fifty = frame("draw:translate(1920, 1080) draw:rotate(180)", 50);
    assert!(fifty.is_err() && frame("", 50).is_err(), "{fifty:?}");
    // An ordinary turned blur stays cheap: a card on a window, and the same
    // with something drawn first (which may make GTK push a frame: the blur
    // is drawn the same either way)...
    let card = |turn: &str| {
        charged(
            "turned-card",
            &format!(
                "draw:save() draw:translate(380, 320) {turn} draw:push_blur(8) draw:rounded_rect(-100, -50, 200, 100, 12, '#336699') draw:pop() draw:restore()"
            ),
            760.0,
            640.0,
        )
        .unwrap()
    };
    let (turned, once) = (
        card("draw:rotate(15)"),
        card("draw:rotate(15) draw:rect(0, 0, 1, 1, '#00000001')"),
    );
    assert!(
        turned.0 < 1.5 * once.0 && turned.0 < 0.03,
        "{turned:?} {once:?}"
    );
    // ...and in a Settings tile of 96 x 56, whose place the meter doesn't
    // know (its blur's content taken as the whole tile): drawn.
    let (theme, _d) = load(
        "turned-tile",
        "return { api = 1, name = 'T', options = {
            { id = 'p', type = 'choice', choices = { { id = 'a' } },
              preview = function(draw, frame, choice)
                  draw:save() draw:translate(48, 28) draw:rotate(15) draw:push_blur(8)
                  draw:rounded_rect(-100, -50, 200, 100, 12, '#336699')
                  draw:pop() draw:restore()
              end } } }",
    );
    let option = &theme.def.options[0];
    let tile = theme
        .preview_at(option, "a", &Ctx::default(), 1.0)
        .map(|_| (theme.api().frame_cost(), theme.api().frame_offscreen()))
        .map_err(|e| e.to_string());
    assert!(
        tile.as_ref().is_ok_and(|t| t.1 < f64::from(1u32 << 20)),
        "{tile:?}"
    );
}

/// 16-CC1 (Medium, Claude's sixteenth review of the meter, against GTK): the
/// meter modelled where GTK 4.24 pushes frames of its own, to tell a blur
/// GTK transforms twice from one it doesn't, and pushed one for calls
/// replay never hands GTK, or hands with a weaker check: (a) a gradient
/// stroke of a path with no contour, (b) a picture replay has no texture
/// for (here a still of a header alone), (d) a linear gradient by an angle
/// over a rect so small replay finds its ends the same (`append_color`).
/// After any of them, 40 window-sized conics in a blur under `scale(-1, 1)`
/// were charged 1.1%, where GTK drew them twice mirrored, on the window.
/// ((c), SVG data ending in a comma, GTK's parser refuses, and so does the
/// meter now: 16-C7.) Since round 19 replay pushes GTK's frame before each
/// blur, so whatever came before it a blur is drawn where it's meant:
/// mirrored onto the window, they are refused; mirrored off it, cheap.
#[test]
fn a_mirrored_blur_is_charged_where_it_is_meant_whatever_came_before_it() {
    let conics = "for _ = 1, 40 do draw:rect(0, 0, 760, 640, gmnb.conic({ center = { 380, 320 }, angle = 30, colors = { '#ff0000', '#00ff00', '#0000ff' } })) end";
    let frame = |onto: &str, before: &str| {
        charged(
            "mirrored-after",
            &format!(
                "local grain = gmnb.image('grain8.png') draw:scale(-1, 1) {onto} {before} \
                 draw:push_blur(1) {conics} draw:pop()"
            ),
            760.0,
            640.0,
        )
    };
    let not_where_meant = [
        ("nothing", ""),
        (
            "(a) a gradient stroke of no contour",
            "draw:stroke(gmnb.path():circle(0, 0, 0), 2, gmnb.linear({ angle = 0, colors = { '#000000', '#ffffff' } }))",
        ),
        ("(b) a picture replay has no texture for", "draw:image(grain, 0, 0, 8, 8)"),
        (
            "(d) an angled gradient whose ends meet",
            "draw:rect(0, 0, 1e-6, 1e-6, gmnb.linear({ angle = 30, colors = { '#000000', '#ffffff' } }))",
        ),
    ]
    .into_iter()
    .filter_map(|(case, before)| {
        let (on, off) = (frame("draw:translate(-760, 0)", before), frame("", before));
        let fine = on.as_ref().is_err_and(|m| m.contains("would cost"))
            && off.as_ref().is_ok_and(|c| c.0 < 0.05);
        (!fine).then(|| format!("{case}: onto the window {on:?}, off it {off:?}"))
    })
    .collect::<Vec<_>>();
    assert!(not_where_meant.is_empty(), "{not_where_meant:#?}");
}

/// The same where GTK did push a frame first: a circle under `scale(0.01)`
/// makes it push one (its check is for no transform at all), and
/// `scale(-100, 100)` after it is GTK's whole chain at the blur. GTK 4.24
/// transformed what the blur holds by that twice (40 conics over 7.6 x 6.4
/// drawn over the window); with GTK's frame pushed first they're drawn
/// once, mirrored, 7.6 x 6.4 px, and charged as the same blur with no
/// frame before it.
#[test]
fn a_blur_after_a_frame_gtk_pushed_is_charged_where_it_is_meant() {
    let conics = "for _ = 1, 40 do draw:rect(0, 0, 7.6, 6.4, gmnb.conic({ center = { 3.8, 3.2 }, angle = 30, colors = { '#ff0000', '#00ff00', '#0000ff' } })) end";
    let blurred = |before: &str| {
        charged(
            "pushed-before",
            &format!(
                "draw:translate(100, 100) {before} draw:translate(-7.6, 0) \
                 draw:push_blur(1) {conics} draw:pop()"
            ),
            760.0,
            640.0,
        )
        .unwrap()
    };
    let (pushed, alone) = (
        blurred("draw:scale(0.01, 0.01) draw:circle(1, 1, 1, '#ffffff') draw:scale(-100, 100)"),
        blurred("draw:scale(-1, 1)"),
    );
    assert!(pushed.0 > 0.0 && pushed.0 < 0.01, "{pushed:?}");
    assert!(
        (pushed.0 - alone.0).abs() <= 1e-3 * alone.0
            && (pushed.1 - alone.1).abs() <= 1e-3 * alone.1,
        "{pushed:?} {alone:?}"
    );
}

/// Steps whose product is no scale at all, each the same both ways or not
/// (`scale(2, 1)`, `scale(1, 2)`, `scale(0.5, 0.5)`), leave a blur where it
/// is meant, and the meter charges it there: GTK may push its frame for
/// them (replay's push before a blur), which moves nothing.
#[test]
fn a_blur_under_steps_that_compose_to_none_is_charged_as_under_none() {
    let cost = |steps: &str| {
        charged(
            "uniform-steps",
            &format!(
                "draw:translate(300, 0) {steps} draw:push_blur(0) \
                 draw:rect(-250, 0, 200, 200, '#ffffff') draw:pop()"
            ),
            400.0,
            300.0,
        )
        .unwrap()
        .0
    };
    let one = cost("");
    let each = cost("draw:scale(0.1, 0.1) draw:scale(3, 3) draw:scale(10 / 3, 10 / 3)");
    let product = cost("draw:scale(2, 1) draw:scale(1, 2) draw:scale(0.5, 0.5)");
    assert!(one > 0.0, "{one}");
    assert!((each - one).abs() <= 1e-6 * one, "{each} {one}");
    assert!((product - one).abs() <= 1e-6 * one, "{product} {one}");
}

/// 16-G1 (Medium): GTK's renderers hand what they draw of a path to Cairo,
/// and the software one all it draws, and Cairo holds coordinates in 24
/// bits and 8 (2^23 = 8,388,608 px). A fill of a curve whose points passed
/// that both ways crashed Cairo, GL and Vulkan alike (from 8,388,600 px, a
/// colour or a gradient, in a blur or not, by where GTK is handed it: under
/// `scale(2)` from half that); a turned box shadow, a stroke of a curve, a
/// rounded rect and a border past it the software one. What lies past 10^5
/// of the window is left out (GTK draws nothing of it there, and it is
/// charged nothing); a shape GTK is handed may reach 2^22 = 4,194,304 at most, where
/// it is drawn (in a blur under a turn too, drawn once since round 19's
/// push), but a rect or a picture (none crashed at 10^7, turned or not, in any paint). The
/// meter's fuzz runs these through GTK first (`G1_CASES`).
#[test]
fn shapes_gtk_cant_draw_are_left_out_or_refused() {
    let drawn = |body: &str| {
        let (theme, _d) = background("g1", "", body);
        run(&theme).map(|d| d.list.ops).map_err(message)
    };
    for body in [
        "draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -1e7, 1):line_to(1e7, 33.06), '#35c2e946')",
        "draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -1e7, 1):line_to(1e7, 33.06), gmnb.linear({ from = { 0, 0 }, to = { 100, 0 }, colors = { '#ff0000', '#0000ff' } }))",
        "draw:scale(2, 2) draw:fill(gmnb.path():curve_to(14, 34.59, 0.5, 0, -5e6, 0.5):line_to(5e6, 16.53), '#35c2e946')",
        "draw:translate(48, 36) draw:rotate(-11.87) draw:scale(1.643, 1.774) draw:translate(-48, -36) \
         draw:shadow(5.2, -13.7, 52.9, 4.85e6, 63.8, { x = -30.07, y = -0.56, blur = 11.64, spread = 26, color = '#6228474c' })",
        "draw:stroke(gmnb.path():move_to(31.4, 8.6e8):curve_to(13, -42.8, 0, 62, 109, 0), 2, '#ff0000')",
        "draw:rounded_rect(-11.8, 46.4, 118, 2.4e8, 1, '#81a85505')",
        "draw:border(75.8, 10, 23.8, 7e8, 21.7, 4, '#6802ae0d')",
        // (Just past 2^22.)
        "draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -4.2e6, 1):line_to(4.2e6, 33.06), '#35c2e946')",
    ] {
        let got = drawn(body);
        assert!(
            got.as_ref().is_err_and(|m| m.contains("4,194,304 at most")),
            "{body}: {got:?}"
        );
    }
    // Drawn: a rect however far, the same mirrored fill with a blur or none, an
    // ordinary card under a turn and an uneven scale in a blur; and within
    // 2^22, what 0.3 drew and a bound of 5 x 10^5 refused (the eighteenth
    // round): a horizon, a circle of radius 10^6 whose top is the window's
    // middle (2 x 10^6 down), a fill and a stroke of a curve to 4 x 10^6,
    // a turned box shadow about 3.9 x 10^6 long on screen, in a blur too.
    for body in [
        "draw:circle(48, 1000036, 1e6, '#335577')",
        // (Text, however far it reaches: none crashed GTK to 1.8 x 10^7.)
        "draw:save() draw:scale(1e5, 1e5) draw:text('Wg', 0, 0.0002, { size = 20 }, '#ffffff') draw:restore()",
        "draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -4e6, 1):line_to(4e6, 33.06), '#35c2e946')",
        "draw:stroke(gmnb.path():move_to(31.4, 4e6):curve_to(13, -42.8, 0, 62, 109, 0), 2, '#ff0000')",
        "draw:translate(48, 36) draw:rotate(-11.87) draw:scale(1.643, 1.774) draw:translate(-48, -36) \
         draw:shadow(5.2, -13.7, 52.9, 2.2e6, 63.8, { x = -30.07, y = -0.56, blur = 11.64, spread = 26, color = '#6228474c' })",
        "draw:push_blur(5) draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -4e6, 1):line_to(4e6, 33.06), '#35c2e946') draw:pop()",
        "draw:rect(-500, -500, 1e7, 1e7, gmnb.radial({ colors = { '#ffffff1a', '#ffffff00' } }))",
        "draw:translate(48, 36) draw:rotate(30) draw:translate(-48, -36) draw:rect(-1e7, -10, 2e7, 20, '#ff0000')",
        "draw:scale(-800, 1) draw:fill(gmnb.path():move_to(0, 0):curve_to(100, 10, 200, 20, 500, 30):line_to(0, 40), '#ffffff')",
        // (In a blur too: GTK 4.24 mirrored it twice, scale(640000, 1), past
        // the bound; with replay's push it is drawn once, where meant.)
        "draw:scale(-800, 1) draw:push_blur(0) draw:fill(gmnb.path():move_to(0, 0):curve_to(100, 10, 200, 20, 500, 30):line_to(0, 40), '#ffffff') draw:pop()",
        "draw:save() draw:translate(48, 36) draw:rotate(15) draw:scale(3, 1) draw:push_blur(8) \
         draw:rounded_rect(-100, -50, 200, 100, 12, '#336699') draw:pop() draw:restore()",
    ] {
        assert!(drawn(body).is_ok(), "{body}: {:?}", drawn(body));
    }
    // Left out: past 10^5 of the window, however far, with nothing of it
    // handed GTK.
    // (Each with its stand-in for GTK's state, a pixel of no colour:
    // 18-C1.)
    let drawing = |ops: Vec<Op>| -> Vec<Op> {
        ops.into_iter()
            .filter(|op| !matches!(op, Op::Ensure { .. }))
            .collect()
    };
    let ops = drawn(
        "draw:circle(2e5, 10, 5, '#ffffff') draw:fill(gmnb.path():move_to(0, 5e6):curve_to(1e7, 5e6, -1e7, 6e6, 1e7, 7e6), '#ffffff') \
         draw:rect(10, 10, 5, 5, '#ffffff')",
    )
    .unwrap();
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op, Op::Ensure { .. }))
            .count(),
        2,
        "{ops:?}"
    );
    let ops = drawing(ops);
    assert_eq!(ops.len(), 1, "{ops:?}");
    // A mask whose mask is all left out keeps a stand-in: an inverted mask
    // of nothing would draw its source as it is, one of what is off the
    // window draws it as GTK did.
    let ops = drawn(
        "draw:push_mask('inverted-luminance') draw:circle(2e5, 10, 5, '#ffffff') draw:pop() \
         draw:rect(0, 0, 10, 10, '#ffffff') draw:pop()",
    )
    .unwrap();
    let ops = drawing(ops);
    assert!(
        matches!(&ops[..], [Op::PushMask(_), Op::Rect { rect, paint: Paint::Color(c) }, Op::Pop, Op::Rect { .. }, Op::Pop]
            if rect[0] < -1.0e5 && c[3] > 0.0 && c[3] < 0.01),
        "{ops:?}"
    );
}

// ---- Astra's sixteenth review (the meter): its probes --------------------------

/// A preview drawing its circles under translations alone, in a tile.
fn tile_held(name: &str, body: &str) -> Result<f64, String> {
    let (theme, _d) = load(
        name,
        &format!(
            "return {{ api = 1, name = 'T', options = {{
                {{ id = 'p', type = 'choice', choices = {{ {{ id = 'a' }} }},
                  preview = function(draw, frame, choice)
                      {body}
                  end }} }} }}"
        ),
    );
    let option = &theme.def.options[0];
    theme
        .preview_at(option, "a", &Ctx::default(), 1.0)
        .map(|_| theme.api().frame_offscreen())
        .map_err(|e| e.to_string())
}

/// A preview drawing `body` in a tile at `density`: what it holds.
fn tile_held_at(name: &str, body: &str, density: f32) -> f64 {
    let (theme, _d) = load(
        name,
        &format!(
            "return {{ api = 1, name = 'T', options = {{
                {{ id = 'p', type = 'choice', choices = {{ {{ id = 'a' }} }},
                  preview = function(draw, frame, choice)
                      {body}
                  end }} }} }}"
        ),
    );
    let option = &theme.def.options[0];
    theme
        .preview_at(option, "a", &Ctx::default(), density)
        .map(|_| theme.api().frame_offscreen())
        .unwrap()
}

/// `held` is `want`, but for the rounding of a sum of seen parts and the
/// rest of each mask.
fn assert_held(held: f64, want: f64) {
    assert!((held - want).abs() <= 1e-9 * want, "{held} != {want}");
}

/// A path GL keeps a mask of (its box at most 256 device pixels each way)
/// holds its whole mask in a preview's tile, however little of it is seen
/// (Astra's round-23 tiles review 2: circles of radius 127 at the tile's
/// edge, 3 px of each seen, were counted next to nothing; GL kept 393 MB of
/// masks for each tile of 1,500, and Settings came to 2.4 GB). At 2 the
/// screen may be of any scale past 1 (fractional, rounded up), where GL
/// keeps it: its mask as at 2, up to an atlas item (256 px each way, and the
/// padding). At 3 (past 2), 508 px or more each way, past an atlas item, GL
/// draws it afresh: as seen.
#[test]
fn a_tiles_path_mostly_outside_it_holds_its_whole_mask() {
    let body = "for _ = 1, 100 do draw:circle(-124, frame.height / 2, 127, '#336699') end";
    // (254 px across: 4 × 257² bytes each.)
    assert_held(
        tile_held_at("tile-edge", body, 1.0),
        100.0 * 4.0 * 257.0 * 257.0,
    );
    assert_held(
        tile_held_at("tile-edge", body, 2.0),
        100.0 * 4.0 * 259.0 * 259.0,
    );
    let seen = tile_held_at("tile-edge", body, 3.0);
    assert!(seen < 100.0 * 8.0 * 4.0 * 3.0 * 56.0 * 9.0, "{seen}");
}

/// Astra's round-23 tiles review 3, #2: GTK draws at the surface's scale,
/// fractional and below the whole number GMNB is told, so a path's mask is
/// counted wherever GTK could keep one: past an atlas item only at the least
/// scale the screen may be (at 2, more than 1; at 1, anything), its bytes at
/// the most. At 150%, a circle of 160 px at the tile's edge is 320 at 2 and
/// was counted as seen, but 240 to GTK, which keeps its mask (4 × 259² bytes
/// counted, an atlas item). At 1, a circle of 400 px: GTK keeps it at a
/// scale of 0.6 or less. At 3, the 160 px circle is past an atlas item at
/// 2 and more: as seen.
#[test]
fn a_tiles_path_counts_its_mask_at_any_scale_the_screen_may_have() {
    let edge = |r: u32| {
        format!(
            "for _ = 1, 10 do draw:circle({}, frame.height / 2, {r}, '#336699') end",
            1 - i64::from(r)
        )
    };
    let item = 4.0 * 259.0 * 259.0;
    assert_held(tile_held_at("tile-frac-2", &edge(80), 2.0), 10.0 * item);
    assert_held(tile_held_at("tile-frac-1", &edge(200), 1.0), 10.0 * item);
    let seen = tile_held_at("tile-frac-3", &edge(80), 3.0);
    assert!(seen < 10.0 * 8.0 * 9.0 * 2.0 * 56.0, "{seen}");
}

/// Claude's round-23 tiles review 3, #1: under a turn (one of no whole
/// number of quarter turns), GTK 4.24 rounds the scale it keeps a path's
/// mask at up to a power of two each way (`determine_scale_and_subpixel_
/// grid`): `rotate(0.01) scale(1.01)` kept 2 at a scale of 1 and 4 at 2,
/// and GL held 3.9 times what was counted (tiles within the pool ended GMNB
/// at its ceiling at 2). Counted at twice the pixels each way, from the
/// path's own box: circles of radius 30 at the tile's edge, at 2, 4 × 246²
/// bytes each (2 × 60 × 1.01 × 2 = 242.4 px each way), against 4 × 125²
/// unturned; at 1, 4 × 125² against 4 × 64². A turn undone after a call
/// is one GTK keeps in its chain (its category is the least of its links'):
/// counted so too; a quarter turn, GTK's dihedral, is no such turn.
#[test]
fn a_tiles_path_under_a_turn_counts_the_mask_gtk_rounds_up() {
    let circles = |turn: &str| {
        format!(
            "for _ = 1, 10 do draw:save() draw:translate(-29, frame.height / 2) {turn} \
             draw:scale(1.01) draw:circle(0, 0, 30, '#336699') draw:restore() end"
        )
    };
    let each = |side: f64| 10.0 * 4.0 * side * side;
    let turned = circles("draw:rotate(0.01)");
    let plain = circles("");
    assert_held(tile_held_at("tile-turn-2", &turned, 2.0), each(246.0));
    assert_held(tile_held_at("tile-plain-2", &plain, 2.0), each(125.0));
    assert_held(tile_held_at("tile-turn-1", &turned, 1.0), each(125.0));
    assert_held(tile_held_at("tile-plain-1", &plain, 1.0), each(64.0));
    // (Undone after a call: still GTK's general 2D chain.)
    let undone = circles("draw:rotate(30) draw:rect(0, 0, 1, 1, '#00000001') draw:rotate(-30)");
    let held = tile_held_at("tile-undone", &undone, 2.0);
    assert!(held >= each(246.0), "{held}");
    let quarter = circles("draw:rotate(90)");
    assert_held(tile_held_at("tile-quarter", &quarter, 2.0), each(125.0));
    // (Large under a turn: up to an atlas item, 4 × 259² bytes; past it at
    // the least of its stretches, none.)
    let big = "draw:translate(-99, 28) draw:rotate(10) draw:circle(0, 0, 100, '#336699')";
    assert_held(tile_held_at("tile-turn-big", big, 2.0), 4.0 * 259.0 * 259.0);
    let past = "draw:translate(-139, 28) draw:rotate(10) draw:circle(0, 0, 140, '#336699')";
    let seen = tile_held_at("tile-turn-past", past, 2.0);
    assert!(seen < 4.0 * 259.0 * 259.0, "{seen}");
}

/// Claude's round-23 tiles review 3, #2: a tile's text in a colour held
/// nothing as counted, but GL caches every glyph of a run it draws any of, a
/// large one as an image of its own (a tile of 64 texts of 256 bytes near
/// 512 px held 2 GB on GL; twelve ended GMNB). Each byte of a tile's text is
/// counted as a glyph, a square of its font's size (or its box's height) at
/// the scale it is drawn at, twice that each way under a turn, padded: in a
/// gradient as much again beside what the gradient holds. Not seen at all,
/// GTK culls it: nothing. The window's layers count none (round 23's
/// Known, item 6).
#[test]
fn a_tiles_text_counts_the_glyphs_gl_caches_of_it() {
    let text = "draw:text('hello', 4, 4, { size = 40 }, '#ffffff')";
    let at1 = tile_held_at("tile-text-1", text, 1.0);
    assert!(at1 >= 5.0 * 4.0 * 43.0 * 43.0, "{at1}");
    let at2 = tile_held_at("tile-text-2", text, 2.0);
    assert!(at2 >= 5.0 * 4.0 * 83.0 * 83.0, "{at2}");
    let turned = tile_held_at(
        "tile-text-turned",
        "draw:translate(4, 4) draw:rotate(1) draw:text('hello', 0, 0, { size = 40 }, '#ffffff')",
        1.0,
    );
    assert!(turned >= 5.0 * 4.0 * 83.0 * 83.0, "{turned}");
    let big = tile_held_at(
        "tile-text-big",
        "for s = 1, 8 do draw:text(string.rep('x', 256), 0, 0, { size = 500 + s }, '#ffffff') end",
        1.0,
    );
    assert!(big >= 8.0 * 256.0 * 4.0 * 500.0 * 500.0, "{big}");
    let gradient = tile_held_at(
        "tile-text-gradient",
        "draw:text('hello', 4, 4, { size = 40 }, gmnb.linear({ colors = { '#ffffff', '#000000' } }))",
        1.0,
    );
    assert!(gradient > at1, "{gradient} {at1}");
    let away = tile_held_at(
        "tile-text-away",
        "draw:text('hello', 400, 4, { size = 40 }, '#ffffff')",
        1.0,
    );
    assert_eq!(away, 0.0);
    let (_, layer) = charged("layer-text", text, 400.0, 300.0).unwrap();
    assert_eq!(layer, 0.0);
}

/// 16-C1 (Medium): GTK 4.24 drew a blur's content twice transformed only as
/// a fact of its snapshot (a `push_blur` under a turn, a mirror or an uneven
/// scale, before round 19's push), never because the meter's doubles and
/// GTK's floats differ: translations alone (1e6, then 0.01, then -1e6: the
/// 0.01 lost in a float) were taken as a blur GTK transforms twice, and in a
/// tile each circle was charged the whole tile (25 of them, 1,075,200 bytes:
/// refused; 0.3, 800). Translations alone are charged as unmoved.
#[test]
fn translation_only_tile() {
    let moved = "draw:translate(1e6, 0) draw:translate(0.01, 0) draw:translate(-1e6, 0)";
    let circles = "for i = 1, 25 do draw:circle(2 * i, 12, 1, '#ffffff') end";
    let held = tile_held("translation-only-tile", &format!("{moved} {circles}"));
    // (Each circle's whole mask, as GL keeps it: 4 × 5² bytes; 2,500 in all.)
    assert!(held.as_ref().is_ok_and(|h| *h <= 2500.0), "{held:?}");
    // On a window, as unmoved.
    let (moved_cost, _) = charged(
        "translation-only",
        &format!("{moved} {circles}"),
        400.0,
        300.0,
    )
    .unwrap();
    let (plain, _) = charged("translation-none", circles, 400.0, 300.0).unwrap();
    assert!((moved_cost - plain).abs() <= 1e-9, "{moved_cost} {plain}");
}

/// 16-C3: a blur inside another under an uneven scale is held to 1,000
/// pixels on screen as GTK draws it: under `scale(20, 1)` and a
/// `push_blur(0)`, a `push_blur(51)` is 1,020 pixels across. (GTK 4.24
/// drew one of 11 under `scale(10, 1)` 1,100 across, transformed twice;
/// with replay's push before a blur, round 19, it is 110 across.)
#[test]
fn a_blur_in_a_blur_under_an_uneven_scale_is_held_to_its_reach_as_drawn() {
    let nested = |s: u32, r: u32| {
        format!(
            "draw:scale({s}, 1) draw:push_blur(0) draw:push_blur({r}) \
             draw:rect(0, 0, 10, 10, '#ffffff') draw:pop() draw:pop()"
        )
    };
    let over = charged("blur-in-uneven", &nested(20, 51), 400.0, 300.0);
    assert!(
        over.as_ref()
            .is_err_and(|m| m.contains("a blur of more than 1000 pixels on screen")),
        "{over:?}"
    );
    // (At 49, 980 pixels, and 16-C3's 11 under `scale(10, 1)`, 110: not
    // refused for their radius, whatever their surface costs.)
    for (s, r) in [(20, 49), (10, 11)] {
        let under = charged("blur-in-uneven-ok", &nested(s, r), 400.0, 300.0);
        assert!(
            under
                .as_ref()
                .err()
                .is_none_or(|m| !m.contains("pixels on screen")),
            "{s} {r}: {under:?}"
        );
    }
}

/// 16-C5: a shadow in a mirrored blur is drawn and charged where it is
/// meant, mirrored once: under `scale(-1, -1)` about the window's middle
/// the rect at (-200, 24) is off the window and its shadow, 220 to the
/// right, on it, as unmirrored; about the origin both are off it. (GTK 4.24
/// drew them mirrored twice, and the meter charged them where meant too.)
#[test]
fn a_shadow_in_a_mirrored_blur_is_charged_where_it_is_meant() {
    let shadow = "draw:push_shadow({ { x = 220, y = 0, blur = 0, color = '#000000' } }) \
                  draw:rect(-200, 24, 8, 8, '#ffffff') draw:pop()";
    let blurred = |turn: &str| {
        charged(
            "mirrored-shadow",
            &format!("{turn} draw:push_blur(0) {shadow} draw:pop()"),
            400.0,
            300.0,
        )
        .unwrap()
    };
    let (mirrored, away, plain) = (
        blurred("draw:translate(400, 300) draw:scale(-1, -1)"),
        blurred("draw:scale(-1, -1)"),
        blurred(""),
    );
    assert!(plain.0 > 0.0, "{plain:?}");
    assert!(
        (mirrored.0 - plain.0).abs() <= 1e-6 * plain.0,
        "{mirrored:?} {plain:?}"
    );
    assert!(away.0 < 1e-3 * plain.0, "{away:?} {plain:?}");
}

/// 16-C6: an effect around an ordinary child and one in a mirrored blur is
/// one surface over both, where they are drawn, as GTK makes it: here a blur
/// over a rect at the top left and one mirrored about the window's middle
/// from the bottom right to beside it is the same small surface as the two
/// unmirrored, not the window's. (GTK 4.24 drew the second mirrored twice,
/// at the bottom right, and the meter held the window's surface.)
#[test]
fn an_effect_around_ordinary_and_mirrored_children_is_one_surface_where_they_are() {
    let (mixed, mixed_held) = charged(
        "mixed-children",
        "draw:push_blur(4) draw:rect(0, 0, 10, 10, '#ffffff') draw:save() \
         draw:translate(400, 300) draw:scale(-1, -1) draw:push_blur(0) \
         draw:rect(380, 280, 10, 10, '#ffffff') draw:pop() draw:restore() draw:pop()",
        400.0,
        300.0,
    )
    .unwrap();
    let (plain, plain_held) = charged(
        "mixed-plain",
        "draw:push_blur(4) draw:rect(0, 0, 10, 10, '#ffffff') draw:push_blur(0) \
         draw:rect(10, 10, 10, 10, '#ffffff') draw:pop() draw:pop()",
        400.0,
        300.0,
    )
    .unwrap();
    let (window, window_held) = charged(
        "mixed-window",
        "draw:push_blur(4) draw:rect(0, 0, 10, 10, '#ffffff') \
         draw:rect(380, 280, 10, 10, '#ffffff') draw:pop()",
        400.0,
        300.0,
    )
    .unwrap();
    assert!(
        (mixed - plain).abs() <= 1e-6 * plain
            && (mixed_held - plain_held).abs() <= 1e-6 * plain_held,
        "{mixed} {mixed_held} / {plain} {plain_held}"
    );
    assert!(
        mixed_held < 0.1 * window_held,
        "{mixed_held} against the window's {window_held} ({window})"
    );
}

/// 16-C2: the software renderer's blur makes its surface in the blur's own
/// coordinates: under a frame GTK pushed for something drawn before (a
/// circle under `scale(0.25)`), a blur of a 320 x 240 rect makes a surface
/// of 320 x 240 and more, though it is 80 x 60 on screen.
#[test]
fn a_blur_under_a_shrinking_frame_holds_its_surface_in_its_own_coordinates() {
    let (_, held) = charged(
        "shrunk-blur",
        "draw:scale(0.25, 0.25) draw:circle(4, 4, 1, '#ffffff') draw:push_blur(4) \
         draw:rect(0, 0, 320, 240, '#ffffff') draw:pop()",
        400.0,
        300.0,
    )
    .unwrap();
    assert!(held > 320.0 * 240.0 * 4.0, "{held}");
}

/// 16-C4: an outset box shadow under a scale is GTK's box: its outline and
/// offset scaled, its spread and blur not. Under `scale(0.25)` a shadow of
/// spread 40 at 440 reaches 70 on screen, 26 columns into a 96-wide layer
/// (the meter scaled its spread too, to 10, and charged nothing).
#[test]
fn a_scaled_outset_shadow_is_gtks_box() {
    let (cost, _) = charged(
        "scaled-shadow",
        "draw:scale(0.25, 0.25) draw:shadow(440, 80, 40, 40, 0, { spread = 40, color = '#000000' })",
        96.0,
        56.0,
    )
    .unwrap();
    assert!(cost > 0.0, "{cost}");
}
/// SVG data with a comma after the last number, or before a command, is
/// data GTK's parser makes no path of (`gsk_path_parse_full`): it draws
/// nothing of it, and nothing is charged for it. 16-C7 refused it, and a
/// 0.3 theme with such data failed where it had drawn nothing (Claude's
/// seventeenth review, the meter, 17-CE1: taken again, as nothing). A comma
/// between numbers, or between sets of one command, is fine.
#[test]
fn svg_data_with_a_comma_gtk_refuses_draws_nothing() {
    for d in [
        "M0 0 L10 10,",
        "M0 0 L10 10 , ",
        "M0 0,L10 10",
        "M0 0 L1 1,Z",
        "M0,0,",
    ] {
        let (theme, _d) = background(
            "svg-comma",
            "",
            &format!(
                "draw:fill(gmnb.svg_path('{d}'), '#ffffff') draw:stroke(gmnb.svg_path('{d}'), 4, '#ffffff')"
            ),
        );
        let drawn = run(&theme).map_err(message);
        assert!(drawn.is_ok(), "{d}: {drawn:?}");
        assert_eq!(theme.api().frame_cost(), 0.0, "{d}: charged");
        assert_eq!(
            gmnb_theme::path::svg_shape(d).unwrap().2,
            None,
            "{d}: a box"
        );
    }
    // 0.3-style themes (Claude's seventeenth review, 17-CE1): such a path
    // made at the top of the file, or in `draw`, loads, the rest of the
    // layer is drawn, and the theme is told once.
    for (top, body) in [
        (
            "local P = gmnb.svg_path('M0 0 L10 10 L10 0,')",
            "draw:fill(P, '#ffffff')",
        ),
        (
            "",
            "draw:fill(gmnb.svg_path('M0 0 L10 10 L10 0,'), '#ffffff')",
        ),
    ] {
        let (theme, _d) = background(
            "svg-comma-0.3",
            top,
            &format!("{body} draw:rect(1, 1, 8, 8, '#ff0000') {body}"),
        );
        let drawn = run(&theme).map_err(message).expect("the layer draws");
        assert_eq!(
            drawn
                .list
                .ops
                .iter()
                .filter(|op| matches!(op, Op::Rect { .. }))
                .count(),
            1,
            "{top}: the rest of the layer"
        );
        let notes = format!("{:?}", theme.take_draw_notes());
        assert_eq!(
            notes.matches("of which GTK makes no path").count(),
            1,
            "{notes}"
        );
        run(&theme).unwrap();
        assert!(
            !format!("{:?}", theme.take_draw_notes()).contains("no path"),
            "told once"
        );
    }
    for d in [
        "M0,0 L10,10",
        "M0 0 L10 10, 20 20",
        "M0 0 L 10 , 10 Z",
        "M0 0 A5 5 0 0,1 10 10",
    ] {
        let (theme, _d) = background(
            "svg-comma-ok",
            "",
            &format!("draw:fill(gmnb.svg_path('{d}'), '#ffffff')"),
        );
        assert!(run(&theme).is_ok(), "{d}");
        assert!(
            theme.api().frame_cost() > 0.0,
            "{d}: drawn, and charged nothing"
        );
    }
}

/// The meter's fuzz against GTK (round 16): GTK's software renderer blurs
/// with three box passes of half the radius rounded up
/// (`blur_image_surface`, GTK 4.24), which carry a blur under two pixels
/// three pixels past what it blurs, further than its reach as GTK boxes
/// it (none, below a pixel): a blur reaches as far as that (it reached
/// 0.4 px of a blur of 0.3, and GTK inked 3 px beyond).
#[test]
fn a_small_blur_reaches_as_far_as_gtks_passes_carry_it() {
    let (theme, _d) = background(
        "small-blur",
        "",
        "draw:push_blur(0.3) draw:rect(10, 10, 20, 20, '#ffffff') draw:pop()",
    );
    theme
        .draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(96.0, 72.0),
        )
        .unwrap();
    let c = theme.api().frame_charged().expect("charged");
    assert!(
        c[0] <= 7.0 && c[1] <= 7.0 && c[2] >= 33.0 && c[3] >= 33.0,
        "{c:?}"
    );
}

/// Astra's eighteenth review, C5: a shape left out (past 10^5 of what can
/// be seen: 16-G1's cull) is charged nothing, its crossings, dashes and
/// font included: the verdict comes before them. A dashed stroke of 16,000
/// dashes, a fill of many crossing edges and text in fonts of its own
/// there cost nothing; the same on the window does.
#[test]
fn r18_what_is_left_out_is_charged_nothing() {
    let far = "draw:translate(3e5, 0)";
    let stroke = "draw:stroke(gmnb.path():move_to(0, 10):line_to(16000, 10), { width = 1, dash = { 0.5, 0.5 } }, '#ffffff')";
    let mut zigzag = String::from("gmnb.path():move_to(0, 0)");
    for i in 0..400 {
        zigzag.push_str(&format!(":line_to({}, {})", (i * 7) % 90, (i * 13) % 70));
    }
    let fill = format!("draw:fill({zigzag}:close(), '#ffffff')");
    let texts: String = (0..12)
        .map(|i| {
            format!(
                "draw:text('a b c', 0, 20, {{ size = {} }}, '#ffffff') ",
                9 + i
            )
        })
        .collect();
    for body in [stroke.to_string(), fill.clone(), texts.clone()] {
        let (theme, _d) = background("culled-cost", "", &format!("{far} {body}"));
        let drawn = run(&theme).map_err(message).expect("drawn");
        assert!(
            drawn
                .list
                .ops
                .iter()
                .all(|op| matches!(op, Op::Translate(..) | Op::Ensure { .. })),
            "{body}"
        );
        // (But its stand-in for GTK's state, a pixel: 18-C1.)
        assert!(
            theme.api().frame_cost() < 1e-4,
            "charged, left out: {body}: {}",
            theme.api().frame_cost()
        );
        let (theme, _d) = background("seen-cost", "", &body);
        run(&theme).map_err(message).expect("drawn");
        assert!(theme.api().frame_cost() > 0.0, "{body}");
    }
}

/// A path's call left out (16-G1's cull) inside blurs under a turn: its
/// stand-in (18-C1) is a fill GTK makes no node of, so the blurs around it
/// hold nothing of it and cost what they cost empty. Charged as a pixel, it
/// gave each blur a surface (one GTK 4.24 turned twice, charged anywhere it
/// might land): of the fuzz's frames, 3 more were refused and 30 charged
/// more than 4 times b691bef's (round 18's base-against-head check), and
/// 2,487 of 1,006,069 were charged bytes for a frame GTK has no node of.
#[test]
fn r18_a_paths_stand_in_holds_no_effect_open() {
    let turn = "draw:translate(48, 36) draw:rotate(75) draw:translate(-48, -36)";
    let fill = "draw:translate(-1e7, -8e8) draw:fill(gmnb.path():move_to(0, 0):line_to(90, 0):line_to(0, 70):close(), '#ffffff')";
    let cost = |inside: &str| {
        let body = format!(
            "draw:save() {turn} draw:push_blur(18) draw:push_blur(10) {inside} draw:pop() draw:pop() draw:restore()"
        );
        let (theme, _d) = background("stand-in-blur", "", &body);
        let drawn = run(&theme).map_err(message).expect("drawn");
        (theme.api().frame_cost(), drawn.list.ops)
    };
    let (empty, _) = cost("");
    let (left_out, ops) = cost(fill);
    assert!(
        ops.iter().any(|op| matches!(
            op,
            Op::Ensure {
                kind: gmnb_theme::draw::Ensure::Identity,
                ..
            }
        )),
        "the fill has its stand-in: {ops:?}"
    );
    assert!(
        left_out <= empty + 1e-6,
        "charged {left_out}, the blurs empty {empty}"
    );
}

/// Astra's eighteenth review, C2, and Claude's, also in 0.3: Cairo draws
/// what a `push_shadow` holds once for each of its shadows and once itself,
/// so shadows nested `d` deep draw it 2^d times (one shadow each), 3^d (two
/// each); the meter added each level's once. Measured as Claude had it, 12
/// deep of one shadow around a rect took Cairo 6.9 s and was charged 15.7%.
/// Charged now by the copies: each level of one shadow nested in another
/// about doubles the cost, of two about triples it, and 12 deep is past the
/// allowance (the outermost level's copies aren't charged: round 19).
#[test]
fn r18_nested_shadows_are_charged_by_the_copies_drawn() {
    let nested = |depth: usize, shadows: usize| {
        let one = "{ x = 2, y = 2, blur = 4, color = '#00000080' }";
        let list = vec![one; shadows].join(", ");
        let open = format!("draw:push_shadow({{ {list} }}) ").repeat(depth);
        let close = "draw:pop() ".repeat(depth);
        format!("{open}draw:rect(10, 10, 60, 40, '#336699') {close}")
    };
    let cost = |body: &str| {
        let (theme, _d) = background("nested-shadows", "", body);
        run(&theme)
            .map(|_| theme.api().frame_cost())
            .map_err(message)
    };
    let mut last = cost(&nested(1, 1)).unwrap();
    for depth in 2..=6 {
        let now = cost(&nested(depth, 1)).unwrap();
        assert!(now > 1.8 * last, "depth {depth}: {now} after {last}");
        last = now;
    }
    let (two3, two4) = (cost(&nested(3, 2)).unwrap(), cost(&nested(4, 2)).unwrap());
    assert!(two4 > 2.7 * two3, "{two3} {two4}");
    let deep = cost(&nested(12, 1));
    assert!(
        deep.as_ref().is_err_and(|e| e.contains("would cost")),
        "{deep:?}"
    );
}

/// The coordinator's decision after round 18's measurements: Cairo draws
/// what a `push_shadow` holds once for each of its shadows and once itself,
/// but a single level's copy is drawn into the shadow's own surface, whose
/// blur the shadow's charge already holds: measured on Cairo, 12 sequential
/// levels of one shadow took 0.75 ms and 6 nested 4.9 ms, 12 nested 333 ms
/// (about 2^6 times 6), which the multiplier from the second nested level
/// on tracks (4.6% and 306%; from the first, 9.0% and 613%). So what one
/// level holds is charged once, and each level nested inside another
/// multiplies by its shadows and one.
#[test]
fn r19_a_single_shadow_level_charges_its_content_once() {
    let mut zigzag = String::from("gmnb.path():move_to(0, 0)");
    for i in 0..400 {
        zigzag.push_str(&format!(":line_to({}, {})", (i * 7) % 90, (i * 13) % 70));
    }
    let body = format!("draw:fill({zigzag}:close(), '#336699')");
    let shadow = "draw:push_shadow({ { x = 2, y = 2, blur = 0, color = '#00000080' } })";
    let cost = |depth: usize| {
        let open = format!("{shadow} ").repeat(depth);
        let close = "draw:pop() ".repeat(depth);
        let (theme, _d) = background("one-shadow", "", &format!("{open}{body} {close}"));
        run(&theme).map_err(message).expect("drawn");
        theme.api().frame_cost()
    };
    let (alone, one, two, three) = (cost(0), cost(1), cost(2), cost(3));
    assert!(one < 1.25 * alone, "one level: {one} against {alone} alone");
    assert!(two > 1.8 * one, "two levels: {two} against one's {one}");
    assert!(
        three > 1.8 * two,
        "three levels: {three} against two's {two}"
    );
}

/// Round 19, the coordinator's decisions 2 and 3 (Cairo's limits, which end
/// the process in 0.3 too, measured on GTK 4.24's software renderer with
/// gdb), refused till round 20; since the owner's decision then, Known, as
/// in 0.3: a radial gradient under a turn in a mask of luminance or
/// inverted, and a shadow whose blur's surface passes Cairo's side, are
/// taken. (Only a blur's own surface past it, a case replay's push brought,
/// is refused: `r19_a_blur_past_the_software_renderers_side_is_refused`.)
/// What 0.3 crashed on in a blur under a turn is drawn: replay's push has
/// GTK draw it in the blur's own frame. In the meter fuzz's frame (96 x
/// 72), as the fuzz found them.
#[test]
fn r19_the_renderers_limits_0_3_has_are_known_and_taken() {
    let at = |case: &str, x: f64| -> Result<(f64, f64), String> {
        charged(
            "cairo-limits",
            &case.replace("{X}", &format!("{x:.1}")),
            96.0,
            72.0,
        )
    };
    // A radial gradient filling a path out to `x`, under rotate(48) in a
    // blur inside an inverted-luminance mask (crash-22003-34158): 0.3's
    // Cairo drew it to 400,000 and aborted from 450,000 (its pattern needed
    // a matrix entry of 1.99 x 10^7 there, pixman holding 32,767). With
    // GTK's frame pushed first, the blur's surface holds it unturned: drawn
    // to 2 x 10^6 (and refused past 2^22 for its reach, G1).
    let radial_in_blur = concat!(
        r#"draw:border(104.76604743779248, -4.726111951035177, 76.94172717559199, 22.133547222071456, 16230569.737428034, 75.43638449673252, '#424c9a00') "#,
        r#"draw:push_mask('inverted-luminance') "#,
        r#"draw:fill(gmnb.path():move_to(0.0, -6.394444425124675):quad_to(0.0, 0.0001565171538294159, 3.0, 3.423873387192744e-6):rect(66.78229633778784, 0.0, 78.7842875661635, 49.346723859483475):close():quad_to(85.6575800211364, -4.643226800881843, 76.64323401423134, 6.833878680303464), '#af1a1184', 'winding') "#,
        r#"draw:pop() "#,
        r#"draw:save() "#,
        r#"draw:translate(48, 36) "#,
        r#"draw:rotate(48.28946368642755) "#,
        r#"draw:translate(-48, -36) "#,
        r#"draw:push_blur(10.189878821036658) "#,
        r#"draw:fill(gmnb.path():move_to(0, 0):curve_to(20.14965564455683, 0.0, 0.0, 0.0, {X}, 45.4832694971234):line_to(0, 55.85466758213046), gmnb.radial({ at = { 0.47747426385401026, 0.31478452346854047 }, radius = 'closest-side', colors = { '#c3a45f01', '#cc36b601' } })) "#,
        r#"draw:pop() "#,
        r#"draw:restore() "#,
        r#"draw:fill(gmnb.path():rounded_rect(0.7166310794692592, 48.87560313667643, 14.234129942550897, 23.8950176538369, 14.937457576923263):close():line_to(-2.7619918572009503, 50.5299256649036):line_to(36.67614065386153, 97.70642940638307):circle(-18.951168660019462, 76.48910574295546, 38.0):quad_to(1e-40, 111.45144264707704, 1e-40, 90.48978089785385), '#788e856c', 'winding')  draw:pop() "#,
    );
    for x in [30_000.0, 400_000.0, 450_000.0, 950_884.0, 2_000_000.0] {
        at(radial_in_blur, x).unwrap_or_else(|e| panic!("{x}: {e}"));
    }
    // One under rotate(134) in an inverted-luminance mask, no blur
    // (crash-21006-29035): drawn to 2.5 x 10^6, aborted from 3 x 10^6.
    let radial_in_mask = concat!(
        r#"draw:shadow(1e-40, -104.13791793750707, 52.24914890035975, -8.923432140897587, 79.89348278965683, { x = -69.59784096721376, y = 20.0, blur = 0.07431792463247433, spread = 102.00516115901709, inset = false, color = '#7fc42bb9' }) "#,
        r#"draw:save() "#,
        r#"draw:rotate(134.46636568738217) "#,
        r#"draw:rect(36.0, 2994274.8370495485, -105.73945260591454, 57.74293334526645, gmnb.linear({ angle = 0.0, colors = { '#1a72fa09', '#e07cede2', '#1c0b543f' } })) "#,
        r#"draw:push_mask('inverted-luminance') "#,
        r#"draw:fill(gmnb.path():move_to(41.500709648290275, 0.0):line_to(-4.373850382205216, -13.86207316419213):circle(1.0, 92.42394451455021, 39.70574239159718):move_to(-163.28143632737547, 75.80919269355522):quad_to(23.06769247920638, 19.0, 0.0, -57.924324819707394), '#2699f0e9', 'winding') "#,
        r#"draw:pop() "#,
        r#"draw:border(79.44142510442344, 0.0, 58.689200508393924, 51.53392903982856, 2.709673374667929, 57.413869479245776, '#6cb0752d') "#,
        r#"draw:fill(gmnb.path():move_to(0.00017486059648609732, 16.852916700436005):rounded_rect(1.7818696992184613, 45.02915597501189, 37.48073787975598, 61.30822195804871, 27.477202486388013):circle(19.20590260206044, 0.0, 79.84784065296077):close(), gmnb.radial({ at = { 0.2560985786907827, 0.024258421410816244 }, radius = 'farthest-corner', colors = { '#f215fe35', '#4871fcf4' } }), 'winding') "#,
        r#"draw:fill(gmnb.path():curve_to(0.0, 1.0021945040766056, -133.99534992917086, 95.8759276615625, -134612.82045067873, -19.306204773917628):line_to({X}, 0.0005585353637214363), gmnb.radial({ at = { 0.8572386200754449, 0.489089177037609 }, radius = 'farthest-corner', colors = { '#520bf27c', '#39148801' } }))  draw:pop() "#,
        r#"draw:stroke(gmnb.path():move_to(10, 10), 39.9038027753725, gmnb.linear({ from = { -9.097202640370405, 0.5 }, to = { 59.92893366461047, 0.0 }, colors = { '#c6539d7a', '#5e2d3139' } }))  draw:restore() "#,
    );
    // (Cairo drew it to 2.5 x 10^6 and aborts from 3 x 10^6, as 0.3's did:
    // Known.)
    for x in [1_000.0, 500_000.0, 3_000_000.0] {
        at(radial_in_mask, x).unwrap_or_else(|e| panic!("{x}: {e}"));
    }
    // A curve's fill under scale(0.0077, -0.6) and rotate(171) in a blur
    // holding a shadow (crash-21002-20671): in 0.3 the shadow's blur surface
    // was 17,883 px wide at a control point of 2 x 10^5 (drawn) and 35,699
    // at 4 x 10^5 (Cairo refused it, and GTK ended on a null context). With
    // GTK's frame pushed first the shadow is in the blur's own frame: drawn
    // to 10^7.
    let shadow_in_blur = concat!(
        r#"draw:save() "#,
        r#"draw:scale(0.007663315130143289, -0.5990588129639969) "#,
        r#"draw:save() "#,
        r#"draw:translate(48, 36) "#,
        r#"draw:rotate(171.27635063296174) "#,
        r#"draw:translate(-48, -36) "#,
        r#"draw:push_blur(0.9590876291035157) "#,
        r#"draw:push_shadow({ { x = -8.20747396812082, y = 1e-40, blur = 2.508696954571501, color = '#4105ccd0' } }) "#,
        r#"draw:fill(gmnb.path():line_to(2.282969288708181e-5, 0.0):line_to(75.11197338081422, -5.184855007148686):curve_to(115.11784969056924, 85.05723902257523, {X}, 113.58365059479226, -8.184328361717782, 0.0), '#28787a60', 'even-odd') "#,
        r#"draw:pop() "#,
        r#"draw:pop() "#,
        r#"draw:restore() "#,
        r#"draw:restore() "#,
    );
    for x in [100_000.0, 400_000.0, 1e6, 1e7] {
        at(shadow_in_blur, x).unwrap_or_else(|e| panic!("{x}: {e}"));
    }
    // A shadow under scale(s, 1) and rotate(45) over the window: its blur's
    // surface is the window's clip in its own units, 48,044 px wide under
    // scale(0.001, 1), where Cairo refuses it and GTK ends on a null context
    // (SIGSEGV, with the push and without, and in 0.3): Known, taken.
    let shadow_turned = |s: &str| {
        format!(
            "draw:scale({s}, 1) draw:rotate(45) draw:push_shadow({{ {{ x = 0, y = 0, blur = 4, color = '#000000' }} }}) \
             draw:rect(0, 0, 1e7, 50, '#ff0000') draw:pop()"
        )
    };
    for s in ["0.001", "0.002", "0.004"] {
        at(&shadow_turned(s), 0.0).unwrap_or_else(|e| panic!("{s}: {e}"));
    }
}

/// Astra's eighteenth review, C4, and Claude's, CC2: SVG data GTK makes no
/// path of (17-CE1's comma) is read to its end, as 0.3 read it, and
/// refused for what 0.3 refused anywhere in it: the read stopped at the
/// comma, and what followed, a NUL or a number past a float among it, went
/// to GTK unread. It is a segment of its own (`Segment::NoPath`): its
/// bytes and segments count, it is no part of the shape, nothing of it is
/// handed GTK, and the contour it is in goes on past it.
#[test]
fn r18_svg_data_gtk_makes_no_path_of_is_read_to_its_end() {
    for d in ["M0 0 L10 10,\\0", "M0 0 L90 70, L1e999 0", "M0 0 L1 1, Q 2"] {
        let (theme, _d) = background(
            "svg-no-path",
            "",
            &format!("draw:fill(gmnb.svg_path('{d}'), '#ffffff')"),
        );
        let drawn = run(&theme).map_err(message);
        assert!(drawn.is_err(), "{d}: {drawn:?}");
    }
    let (theme, _d) = background(
        "svg-no-path-ok",
        "",
        "draw:stroke(gmnb.svg_path('M0 0 L50 0,'):line_to(10, 10), 2, '#ffffff')",
    );
    let drawn = run(&theme).map_err(message).expect("drawn");
    let Some(Op::Stroke { path, .. }) = drawn.list.ops.first() else {
        panic!("{:?}", drawn.list.ops);
    };
    assert!(
        matches!(path.segments[0], Segment::NoPath(_)),
        "{:?}",
        path.segments
    );
    // (GTK's builder never moved: the line from its start, (0, 0).)
    assert_eq!(gmnb_theme::path::bounds(path), Some([0.0, 0.0, 10.0, 10.0]));
}

/// Claude's nineteenth review, CC1 (Medium): with replay's push, a blur
/// under a turn and a scale that shrinks one way makes its surface in its
/// own frame, where what it holds can be tens of thousands of pixels wide;
/// past Cairo's 32,767 the software renderer makes none, and leaves the
/// window blank (in a mask of luminance or inverted, the process ends). The
/// model of the renderer left a blur's surface out. A blur's surface past
/// 2^14 a side in its own coordinates is refused, everywhere: under
/// `scale(0.002, 1)` and `rotate(10)` a rect 10^5 wide makes one of 47,296 x
/// 62 (as gdb measured it); 10^4 wide, drawn.
#[test]
fn r19_a_blur_past_the_software_renderers_side_is_refused() {
    let blur = |w: &str, mask: &str| {
        let body = format!(
            "draw:save() draw:scale(0.002, 1) draw:rotate(10) draw:push_blur(4) \
             draw:rect(0, 0, {w}, 50, '#ff0000') draw:pop() draw:restore()"
        );
        let body = match mask {
            "" => body,
            mode => format!(
                "draw:push_mask('{mode}') draw:rect(0, 0, 96, 72, '#ffffff') draw:pop() {body} draw:pop()"
            ),
        };
        charged("blur-side", &body, 96.0, 72.0)
    };
    for mask in ["", "luminance", "inverted-alpha"] {
        let e = blur("1e5", mask).unwrap_err();
        assert!(
            e.contains("a blur whose surface would be 47296 x 62 pixels"),
            "{mask}: {e}"
        );
        blur("1e4", mask).unwrap_or_else(|e| panic!("{mask}: {e}"));
    }
}

/// Astra's nineteenth review, C3: a blur inside an opacity of 0 GTK
/// doesn't draw (it makes a node of no colour in its place), and the
/// software renderer's limits don't refuse it; the same seen, refused.
#[test]
fn r19_what_gtk_draws_nothing_of_is_not_refused() {
    let blur = "draw:save() draw:scale(0.002, 1) draw:rotate(10) draw:push_blur(4) \
                draw:rect(0, 0, 1e5, 50, '#ff0000') draw:pop() draw:restore()";
    let at = |body: &str| charged("drawn-nothing", body, 96.0, 72.0);
    let e = at(blur).unwrap_err();
    assert!(e.contains("a blur whose surface would be"), "{e}");
    at(&format!("draw:push_opacity(0) {blur} draw:pop()")).unwrap();
}

/// Claude's nineteenth review, CC2 (Medium), and Astra's, C6: what nested
/// shadows left open hold was charged once as the frame ended, not as many
/// times as Cairo draws it (14 levels left open were taken at 40.9% of a
/// frame, and took Cairo 109.5 s). Left open, they are closed as a pop
/// closes them: charged as popped.
#[test]
fn r19_shadows_left_open_are_charged_as_popped() {
    let mut zigzag = String::from("gmnb.path():move_to(0, 0)");
    for i in 0..200 {
        zigzag.push_str(&format!(":line_to({}, {})", (i * 7) % 90, (i * 13) % 70));
    }
    let body = format!("draw:fill({zigzag}:close(), '#336699')");
    for depth in [2, 4, 6] {
        let open =
            "draw:push_shadow({ { x = 2, y = 2, blur = 0, color = '#00000080' } }) ".repeat(depth);
        let popped = charged(
            "shadows-popped",
            &format!("{open}{body} {}", "draw:pop() ".repeat(depth)),
            96.0,
            72.0,
        )
        .unwrap();
        let left = charged("shadows-left", &format!("{open}{body}"), 96.0, 72.0).unwrap();
        assert!(
            (left.0 - popped.0).abs() <= 1e-9 * popped.0 && left.1 == popped.1,
            "{depth}: left open {left:?}, popped {popped:?}"
        );
    }
}

/// Astra's nineteenth review, C2: a clear shadow (`gdk_color_is_clear`) is
/// no copy: GTK's software renderer skips it, and draws what the level
/// holds once for each shadow it draws and once itself. Six nested levels
/// of a clear shadow were charged 2^6 copies; they cost what one level of
/// a drawn one does, about.
#[test]
fn r19_clear_shadows_are_no_copies() {
    let mut zigzag = String::from("gmnb.path():move_to(0, 0)");
    for i in 0..200 {
        zigzag.push_str(&format!(":line_to({}, {})", (i * 7) % 90, (i * 13) % 70));
    }
    let body = format!("draw:fill({zigzag}:close(), '#336699')");
    let cost = |color: &str, depth: usize| {
        let open =
            format!("draw:push_shadow({{ {{ x = 2, y = 2, blur = 0, color = '{color}' }} }}) ")
                .repeat(depth);
        charged(
            "clear-copies",
            &format!("{open}{body} {}", "draw:pop() ".repeat(depth)),
            96.0,
            72.0,
        )
        .unwrap()
        .0
    };
    let (clear, drawn, one) = (
        cost("#00000000", 6),
        cost("#00000080", 6),
        cost("#00000080", 1),
    );
    assert!(
        clear < 2.0 * one && drawn > 10.0 * clear,
        "{clear} {drawn} {one}"
    );
}

/// Astra's nineteenth review, C7: a blurred shadow's surface is the clip's
/// extents in its own units at the transform's scales
/// (`gsk_cairo_blur_start_drawing`), which under a turn and a scale that
/// shrinks one way is far larger than its box on the screen; it was charged
/// as that box (its side alone was checked). Under `scale(0.02, 1)` and
/// `rotate(45)`, a shadow blurred by 4 over the 96 x 72 window blurs about
/// 2,400 x 96 pixels: charged and held for them.
#[test]
fn r19_a_shadows_own_surface_is_charged() {
    let shadow = |t: &str| {
        charged(
            "shadow-own",
            &format!(
                "draw:save() {t} draw:push_shadow({{ {{ x = 0, y = 0, blur = 4, color = '#000000' }} }}) \
                 draw:rect(0, 0, 1e5, 50, '#ff0000') draw:pop() draw:restore()"
            ),
            96.0,
            72.0,
        )
        .unwrap()
    };
    let (turned, plain) = (shadow("draw:scale(0.02, 1) draw:rotate(45)"), shadow(""));
    assert!(
        turned.0 > 10.0 * plain.0 && turned.1 > 1.0e6,
        "{turned:?} {plain:?}"
    );
}

/// Astra's twentieth review, C1, and Claude's, M1: the software renderer
/// makes a blur's surface of its node's box, all that was handed GTK in it
/// whether it is seen or not, met with the clip in the blur's own units;
/// the meter's was of what was seen. Under `scale(0.002, 1)` and
/// `rotate(10)` a blur of a rect at 0 and one at 47,000 (off the window)
/// makes one of 47,022 x 62: the frame was taken and drawn blank, and in a
/// luminance mask the process ended. Refused; without the far rect, taken.
#[test]
fn r20_a_blurs_surface_holds_all_it_was_handed() {
    let frame = |mask: &str, far: &str| {
        let blur = format!(
            "draw:save() draw:scale(0.002, 1) draw:rotate(10) draw:push_blur(4) \
             draw:rect(0, 0, 10, 50, '#ff0000') {far} draw:pop() draw:restore()"
        );
        let body = match mask {
            "" => blur,
            mode => format!(
                "draw:push_mask('{mode}') draw:rect(0, 0, 96, 72, '#ffffff') draw:pop() {blur} draw:pop()"
            ),
        };
        charged("blur-handed", &body, 96.0, 72.0)
    };
    for mask in ["", "luminance"] {
        let e = frame(mask, "draw:rect(47000, 0, 10, 50, '#ff0000')").unwrap_err();
        assert!(
            e.contains("a blur whose surface would be 47022 x 62"),
            "{mask}: {e}"
        );
        frame(mask, "").unwrap_or_else(|e| panic!("{mask}: {e}"));
    }
}

/// Astra's twenty-first review, #4: each shape was put in every blur's box
/// at once, past the clips between, so a clip inside a blur let through,
/// for the blur's surface, what GTK cuts away. In round 20's frame, a clip
/// of 20 x 60 inside the blur (the rect at 47,000 wholly outside it, the
/// one at 0 inside) is taken: the blur's surface is GTK's, its clip node's
/// box (its children's box, 47,010 wide, met with the clip: 20 x 50) grown
/// by the blur's reach, 32 x 62; without the far rect, 22 x 62.
#[test]
fn r21_a_clip_inside_a_blur_cuts_what_its_surface_holds() {
    let frame = |far: &str| {
        let (theme, _d) = background(
            "blur-clipped",
            "",
            &format!(
                "draw:save() draw:scale(0.002, 1) draw:rotate(10) draw:push_blur(4) \
                 draw:push_clip(0, 0, 20, 60) draw:rect(0, 0, 10, 50, '#ff0000') {far} draw:pop() \
                 draw:pop() draw:restore()"
            ),
        );
        theme
            .draw(
                LayerKind::Background,
                &Ctx::default(),
                &Frame::sized(96.0, 72.0),
            )
            .map(|_| (theme.api().frame_cost(), theme.api().frame_blur_surfaces()))
            .map_err(message)
    };
    let near = frame("").unwrap();
    let both = frame("draw:rect(47000, 0, 10, 50, '#ff0000')").unwrap();
    assert_eq!(near.1, vec![(0, [22.0, 62.0])], "{near:?}");
    assert_eq!(both.1, vec![(0, [32.0, 62.0])], "{both:?}");
    assert!(both.0 < 1.5 * near.0, "{both:?} {near:?}");
}

/// Astra's twenty-first review, #5: two rects beside a 760 x 640 window,
/// one past each side, each beyond the blur's reach: neither is seen, but
/// GTK's blur node spans both, and the software renderer makes and blurs a
/// surface of the whole window (the clip's extents met with it). The side
/// check measured it; the charge and what is held left it out, as nothing
/// in it was seen. Charged and held as a blur over the window is.
#[test]
fn r21_a_blurs_surface_is_charged_where_nothing_in_it_is_seen() {
    let blur = |inside: &str| {
        charged(
            "blur-unseen",
            &format!("draw:push_blur(4) {inside} draw:pop()"),
            760.0,
            640.0,
        )
        .unwrap()
    };
    let beside =
        blur("draw:rect(-40, 0, 10, 640, '#000000') draw:rect(800, 0, 10, 640, '#000000')");
    let over = blur("draw:rect(0, 0, 760, 640, '#00000001')");
    // (The window-wide rect's own fill aside: its surface is the same.)
    let rect = charged(
        "rect-alone",
        "draw:rect(0, 0, 760, 640, '#00000001')",
        760.0,
        640.0,
    )
    .unwrap();
    assert!(
        beside.1 >= 0.99 * over.1 && beside.1 > 0.0,
        "{beside:?} {over:?}"
    );
    assert!(
        beside.0 >= 0.95 * (over.0 - rect.0) && beside.0 > 0.0,
        "{beside:?} {over:?} {rect:?}"
    );
}

/// Astra's twentieth review, C3: what nested shadows hold inside an opacity
/// of 0 was charged as many times as Cairo draws it, though GTK draws none
/// of it (it collects the opacity to a node of no colour). No copies are
/// charged there; its boxes stay. (And since Claude's diff review of round
/// 22, #6, nothing of the shapes', the shadows' or the opacity's own.)
#[test]
fn r20_no_copies_are_charged_inside_an_opacity_of_0() {
    let mut zigzag = String::from("gmnb.path():move_to(0, 0)");
    for i in 0..200 {
        zigzag.push_str(&format!(":line_to({}, {})", (i * 7) % 90, (i * 13) % 70));
    }
    let body = format!("draw:fill({zigzag}:close(), '#336699')");
    let cost = |depth: usize, opacity: &str| {
        let open =
            "draw:push_shadow({ { x = 2, y = 2, blur = 0, color = '#00000080' } }) ".repeat(depth);
        charged(
            "hidden-copies",
            &format!(
                "draw:push_opacity({opacity}) {open}{body} {}draw:pop()",
                "draw:pop() ".repeat(depth)
            ),
            96.0,
            72.0,
        )
        .unwrap()
        .0
    };
    let (hidden, one, shown) = (cost(6, "0"), cost(1, "0"), cost(6, "1"));
    assert!(
        hidden <= 2.0 * one && shown > 10.0 * hidden && shown > 0.0,
        "{hidden} {one} {shown}"
    );
}

/// Round 23 (the two diff reviews of round 22): frames whose blur GTK makes
/// a surface of past the software renderer's side, which the meter boxed
/// smaller than GTK's nodes, each under `scale(0.002, 1)` and `rotate(10)`
/// (or `scale(1, 0.002)`), alone and in a luminance mask (where GTK's
/// process ends). Each is refused, naming the blur's surface as GTK makes it
/// (`layers::blur_matrix` holds the meter's boxes to GTK's own at a tenth of
/// the size); fd663d3 took each, its surface 22 px wide or less.
fn r23_refused(name: &str, body: &str, sides: &str) {
    for mask in ["", "luminance"] {
        let body = match mask {
            "" => format!("draw:save() {body} draw:restore()"),
            mode => format!(
                "draw:push_mask('{mode}') draw:rect(0, 0, 96, 72, '#ffffff') draw:pop() \
                 draw:save() {body} draw:restore() draw:pop()"
            ),
        };
        let e = charged(name, &body, 96.0, 72.0).unwrap_err();
        assert!(
            e.contains(&format!("a blur whose surface would be {sides} pixels")),
            "{name} {mask}: {e}"
        );
    }
}

const R23_SQUASH: &str = "draw:scale(0.002, 1) draw:rotate(10)";

/// Claude's #1 (B1, B2, B3) and Astra's #2: a rounded clip hands on what it
/// holds whole unchanged, a node of no size too (a clip's line, a mask's
/// point): the meter's rounded clip met it with the clip's box and dropped
/// it, and the blur's box past it to a rect 40,000 away was 22 px wide,
/// where GTK's is 40,022. Without the far rect, taken.
#[test]
fn r23_a_rounded_clip_hands_on_a_node_of_no_size() {
    let line = "draw:push_clip(0, 0, 20, 60) draw:rect(-100, 0, 10, 50, '#ff0000') draw:pop()";
    let point = "draw:push_mask('alpha') draw:rect(0, 100, 10, 10, '#ffffff') draw:pop() \
                 draw:rect(0, 0, 10, 10, '#ff0000') draw:pop()";
    for (what, radius, inner) in [("B1", 2, line), ("B2", 2, point), ("B3", 0, line)] {
        let body = |far: &str| {
            format!(
                "{R23_SQUASH} draw:push_blur(4) {far} draw:push_clip(-5, -5, 30, 70, {radius}) {inner} \
                 draw:pop() draw:pop()"
            )
        };
        r23_refused(
            what,
            &body("draw:rect(40000, 0, 10, 50, '#ff0000')"),
            "40022 x 62",
        );
        charged(
            what,
            &format!("draw:save() {} draw:restore()", body("")),
            96.0,
            72.0,
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    }
    // (Astra's: a plain clip's line where it would meet a rect beside it,
    // in a rounded clip, beside a rect at the origin.)
    r23_refused(
        "astra-2",
        &format!(
            "{R23_SQUASH} draw:push_blur(4) draw:rect(0, 0, 10, 50, '#ff0000') \
             draw:push_clip(39950, -10, 100, 80, 4) draw:push_clip(39940, 0, 5, 50) \
             draw:rect(40000, 0, 10, 50, '#ff0000') draw:pop() draw:pop() draw:pop()"
        ),
        "40012 x 62",
    );
}

/// Claude's #2 and Astra's #2: a blend whose parts hold nothing is GTK's node
/// of two of no colour over (0, 0, 0, 0), at its frame's origin; the meter's
/// was no node, and a blur's box was the rect's alone.
#[test]
fn r23_an_empty_blend_is_a_node_at_its_frames_origin() {
    r23_refused(
        "empty-blend",
        &format!(
            "{R23_SQUASH} draw:push_blur(4) draw:rect(40000, 0, 10, 50, '#ff0000') \
             draw:push_blend('screen') draw:pop() draw:pop() draw:pop()"
        ),
        "40022 x 62",
    );
}

/// Claude's #3: GTK's box of a mitred stroke grows its points by the mitre
/// limit's four widths (replay sets none; GSK's is 4), whatever its joins;
/// the meter's grew a line by its width, 10,022 px where GTK's surface is
/// 40,022 x 92.
#[test]
fn r23_a_mitred_stroke_is_boxed_as_gtk_boxes_it() {
    r23_refused(
        "mitred",
        &format!(
            "{R23_SQUASH} draw:push_blur(4) draw:scale(5, 0.01) \
             draw:stroke(gmnb.path():move_to(4000, 0):line_to(4002, 0), 1000, '#ff0000') draw:pop()"
        ),
        "40022 x 92",
    );
}

/// Claude's #4: GTK's text node is its ink, and 127 acute accents on an "a"
/// at a size of 512 ink 22 sizes above it; the meter's box reached one, a
/// surface of 144 x 4,002 where GTK's is 13 x 34,481. Each mark stacked on a
/// letter grows the box by half a size on every side.
#[test]
fn r23_marks_stacked_on_a_letter_are_boxed() {
    r23_refused(
        "marks",
        "draw:scale(1, 0.002) draw:rotate(10) draw:push_blur(4) draw:scale(0.001, 3) \
         draw:text('a' .. string.rep('\\u{301}', 127), 0, 11000, { size = 512 }, '#ff0000') draw:pop()",
        "176 x 35482",
    );
}

/// Astra's #1: a clip pushed under a turn has GTK push a frame of the turn
/// first, and that frame stays after the clip is popped, empty or not: what
/// follows is drawn in it, and boxed turned. The meter left the frame out
/// with the clip of nothing, and boxed two rects 40,000 apart 22 px wide.
#[test]
fn r23_a_clip_of_nothing_keeps_the_frame_gtk_pushed_for_it() {
    r23_refused(
        "kept-frame",
        "draw:scale(0.002, 1) draw:push_blur(4) draw:rotate(45) draw:push_clip(0, 0, 1, 1) draw:pop() \
         draw:rotate(-45) draw:rect(0, 0, 10, 10, '#ff0000') draw:rect(0, 40000, 10, 10, '#ff0000') draw:pop()",
        "20028 x 84",
    );
}

/// Astra's #5 (a frame 0.3 drew, newly refused): replay sets each text in
/// a save of its own, so GTK boxes each in its frame beside what follows;
/// the meter made each turn a frame around the next, the box grown by 1.41
/// at each of 32 turns of 45 degrees, a surface of 48,012 x 84, and refused
/// the frame. Taken, its surface 46 x 58 (GTK's, 21 x 25).
#[test]
fn r23_text_in_a_save_of_its_own_is_boxed_beside_what_follows() {
    let mut turns = String::new();
    for i in 0..32 {
        let a = if i % 2 == 0 { 45 } else { -45 };
        turns += &format!("draw:rotate({a}) draw:text('x', 0, 0, {{ size = 16 }}, '#ffffff') ");
    }
    let (theme, _d) = background(
        "turned-text",
        "",
        &format!(
            "draw:save() draw:scale(0.002, 1) draw:circle(10, 10, 2, '#ff0000') draw:push_blur(4) \
             {turns} draw:pop() draw:restore()"
        ),
    );
    theme
        .draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(96.0, 72.0),
        )
        .map_err(message)
        .unwrap();
    let surfaces = theme.api().frame_blur_surfaces();
    assert!(
        surfaces.len() == 1 && surfaces[0].1[0] < 100.0 && surfaces[0].1[1] < 100.0,
        "{surfaces:?}"
    );
}

/// Astra's #6 (a frame 0.3 drew, newly refused): Cairo clips what a mask
/// holds to the mask's node, its source's met with its mask's, and seven
/// blurs over two rects beside a 760 x 640 window in a mask of a pixel make
/// surfaces of 13 x 13; the meter charged each its surface met with the
/// window, 1,064 points, and refused the frame. In the mask's mask, a
/// blur's surface waits for the source; where that is empty, GTK draws
/// nothing of the mask. Each taken at a hundredth of the allowance or less.
#[test]
fn r23_blurs_in_a_mask_take_its_clip() {
    let beside = "draw:rect(-40, 0, 10, 640, '#000000') draw:rect(800, 0, 10, 640, '#000000')";
    let seven = format!("draw:push_blur(4) {beside} draw:pop() ").repeat(7);
    let pixel = "draw:rect(0, 0, 1, 1, '#ffffff')";
    for body in [
        format!("draw:push_mask('alpha') {pixel} draw:pop() {seven} draw:pop()"),
        format!("draw:push_mask('alpha') {seven} draw:pop() draw:pop()"),
        format!("draw:push_mask('alpha') {seven} draw:pop() {pixel} draw:pop()"),
    ] {
        let (cost, _) =
            charged("masked-blurs", &body, 760.0, 640.0).unwrap_or_else(|e| panic!("{body}: {e}"));
        assert!(cost < 0.01, "{cost} {body}");
    }
    // (Without the mask, GTK makes seven surfaces of the window: refused.)
    assert!(charged("unmasked-blurs", &seven, 760.0, 640.0).is_err());
}

/// Claude's diff review of round 22, #6: in an opacity of 0 GTK makes a
/// node of no colour of what it holds, and draws none of it; the meter
/// still charged each shape its own (its area, its dashes and crossings, a
/// box shadow's blur), a blend all the window and the opacity its group.
/// None of it now: inside, a frame of them costs what the empty opacity
/// does; seen, as before.
#[test]
fn r23_nothing_is_charged_in_an_opacity_of_0() {
    let mut zigzag = String::from("gmnb.path():move_to(0, 0)");
    for i in 0..400 {
        zigzag.push_str(&format!(":line_to({}, {})", (i * 7) % 760, (i * 13) % 640));
    }
    let inside = format!(
        "draw:push_blend('hue') draw:rect(0, 0, 760, 640, '#ff0000') draw:pop() \
         draw:rect(0, 0, 760, 640, '#00ff00') draw:pop() \
         draw:stroke({zigzag}, {{ width = 3, dash = {{ 1, 1 }} }}, '#0000ff') \
         draw:shadow(10, 10, 300, 300, 40, {{ x = 0, y = 0, blur = 60, color = '#000000' }})"
    );
    let cost = |opacity: &str, body: &str| {
        charged(
            "hidden-own",
            &format!("draw:push_opacity({opacity}) {body} draw:pop()"),
            760.0,
            640.0,
        )
        .unwrap()
        .0
    };
    let (hidden, empty, shown) = (cost("0", &inside), cost("0", ""), cost("0.5", &inside));
    assert!(
        hidden <= empty + 1e-9 && shown > 0.05,
        "{hidden} {empty} {shown}"
    );
}

// ---- Round 23, the meter's second round ------------------------------------------------

/// Each blur's surface in a frame: how many blurs are open around it, and
/// its sides.
type Surfaces = Vec<(usize, [f64; 2])>;

/// A frame in a window of `w` x `h` at `density` device pixels to the
/// layer's, with `measure` measuring text if given: its cost, or why it is
/// refused, and each blur's surface.
fn drawn_at(
    name: &str,
    top: &str,
    body: &str,
    [w, h]: [f32; 2],
    density: f32,
    measure: Option<Rc<dyn TextMeasure>>,
) -> Result<(f64, Surfaces), String> {
    let (theme, _d) = background(name, top, body);
    if let Some(m) = measure {
        theme.api().set_measure(m);
    }
    let frame = Frame {
        density,
        ..Frame::sized(w, h)
    };
    theme
        .draw(LayerKind::Background, &Ctx::default(), &frame)
        .map(|_| (theme.api().frame_cost(), theme.api().frame_blur_surfaces()))
        .map_err(message)
}

/// Claude's meter review of round 23's second round, #1, and Astra's, #1:
/// replay hands GTK calls that make no node but check the transform in
/// force, and GTK pushes a frame of the turn for each, which stays: a path's
/// stand-in (a fill far off, left out), a rounded rect of no colour, a fill
/// of a path of no area, a stroke of a path of nothing, a circle of a radius
/// of 10^-40. The meter left each frame out, and boxed a rect after it
/// unturned, 22 px wide in the blur's frame, where GTK's is 40,022 (GTK's
/// process ended in a luminance mask, 5 of 5). Refused; without the call,
/// taken.
#[test]
fn r23b_calls_that_make_no_node_keep_the_frame_gtk_pushes() {
    for (what, call) in [
        (
            "stand-in",
            "draw:fill(gmnb.path():move_to(0, 3e6):line_to(10, 3e6):line_to(10, 3e6 + 10):close(), '#ff0000')",
        ),
        (
            "clear rounded rect",
            "draw:rounded_rect(0, 0, 4, 4, 1, '#ffffff00')",
        ),
        (
            "fill of no area",
            "draw:fill(gmnb.path():move_to(0, 0):line_to(10, 0), '#ff0000')",
        ),
        (
            "stroke of nothing",
            "draw:stroke(gmnb.path(), 2, '#ff0000')",
        ),
        (
            "circle of no box",
            "draw:circle(1000, 1000, 1e-40, '#ff0000')",
        ),
    ] {
        let body = |call: &str| {
            format!(
                "draw:scale(0.002, 1) draw:push_blur(4) draw:rotate(45) {call} draw:rotate(-45) \
                 draw:rect(20000, -20000, 10, 40000, '#ff0000') draw:pop()"
            )
        };
        r23_refused(what, &body(call), "40022 x 84");
        let (_, surfaces) = drawn_at(what, "", &body(""), [96.0, 72.0], 1.0, None)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(
            surfaces.iter().all(|(_, s)| s[0] < 100.0),
            "{what}: {surfaces:?}"
        );
    }
}

/// Astra's meter review of round 23's second round, #2 (newly refused): a
/// clip's edges at whole pixels stay where they are, as Cairo keeps them;
/// the meter grew each by a pixel, and a clip of [2, 3] under a scale of
/// 1/8,192 made the blur's surface 24,578 px wide, where Cairo's is 8,194.
/// Taken, the surface GTK's.
#[test]
fn r23b_a_clip_at_whole_pixels_is_cairos() {
    let (_, surfaces) = drawn_at(
        "snapped",
        "",
        "draw:push_clip(2, 0, 1, 10) draw:scale(1 / 8192, 1) draw:push_blur(1) \
         draw:rect(0, 0, 32768, 10, '#ff0000') draw:pop() draw:pop()",
        [96.0, 72.0],
        1.0,
        None,
    )
    .unwrap();
    assert_eq!(surfaces, vec![(0, [8194.0, 12.0])]);
}

/// Astra's meter review of round 23's second round, #3, and Claude's, #4
/// (newly refused): where what each of a mask's parts surely holds meets,
/// its node is the two met; the meter took GTK's node of nothing at its
/// frame's origin in too wherever a part held text, which it estimates, and
/// a rect at 20,000 met with itself, an "x" beside it, was a surface of
/// 20,016 px. Taken, its surface the rect's. And text the app measures
/// (here a measure of a box as Pango's of "Hello" at a size of 40) surely
/// inks inside its box less a pixel: seven blurs of a mask of it over a
/// rect, refused at 101% of the allowance, cost what the rects do.
#[test]
fn r23b_a_masks_sure_meet_is_not_taken_to_its_origin() {
    let (_, surfaces) = drawn_at(
        "sure-meet",
        "",
        "draw:scale(0.002, 1) draw:push_blur(1) draw:push_mask('alpha') \
         draw:rect(20000, 10, 10, 10, '#ffffff') draw:pop() draw:rect(20000, 10, 10, 10, '#ff0000') \
         draw:text('x', 20012, 10, { size = 8 }, '#ff0000') draw:pop() draw:pop()",
        [96.0, 72.0],
        1.0,
        None,
    )
    .unwrap();
    assert!(
        surfaces.len() == 1 && surfaces[0].1[0] < 100.0,
        "{surfaces:?}"
    );
    struct Hello;
    impl TextMeasure for Hello {
        fn measure(&self, _: &str, font: &Font) -> (f32, f32) {
            (2.6 * font.size, 1.2 * font.size)
        }
        fn ink(&self, _: &str, font: &Font) -> Option<[f32; 4]> {
            let k = font.size / 40.0;
            Some([2.0 * k, 9.0 * k, 96.0 * k, 29.0 * k])
        }
    }
    let one = "draw:push_blur(10) draw:push_mask('alpha') \
               draw:text('Hello', 600, 500, { size = 40 }, '#ffffff') draw:pop() \
               draw:rect(600, 500, 150, 60, '#ff0000') draw:pop() draw:pop() ";
    let seven = one.repeat(7);
    let (cost, surfaces) = drawn_at(
        "masked-text",
        "",
        &seven,
        [760.0, 640.0],
        1.0,
        Some(Rc::new(Hello)),
    )
    .unwrap();
    assert!(cost < 0.2, "{cost}");
    assert!(
        surfaces.len() == 7 && surfaces.iter().all(|(_, s)| s[0] < 140.0 && s[1] < 80.0),
        "{surfaces:?}"
    );
}

/// Astra's meter review of round 23's second round, #4 (newly refused):
/// what inks nothing after the last that does widens text's box nothing;
/// 48 tabs after an "x" at a size of 64, eight sizes each, were 24,704 px
/// in the blur's frame. Taken, the surface the "x"'s.
#[test]
fn r23b_trailing_tabs_widen_nothing() {
    let (_, surfaces) = drawn_at(
        "tabs",
        "",
        "draw:scale(0.002, 1) draw:push_blur(1) \
         draw:text('x' .. string.rep('\\t', 48), 0, 0, { size = 64 }, '#ff0000') draw:pop()",
        [96.0, 72.0],
        1.0,
        None,
    )
    .unwrap();
    assert!(surfaces.iter().all(|(_, s)| s[0] < 200.0), "{surfaces:?}");
}

/// Astra's meter review of round 23's second round, #5 (newly refused): on
/// a screen of more pixels than the window's, replay sets each hard-edged
/// picture in a save of its own, which pops the frame GTK pushes for it:
/// boxed beside what follows, as text is. 32 such pictures at turns of 45
/// and -45 degrees are taken at a scale of 2; at 1, where GTK boxes each
/// frame around the next, refused.
#[test]
fn r23b_hard_pictures_on_a_finer_screen_are_boxed_beside_what_follows() {
    let top = "local grain = gmnb.image(\"grain8.png\")";
    for (what, call) in [
        (
            "image",
            "draw:image(grain, 0, 0, 16, 16, { filter = 'nearest' })",
        ),
        (
            "tile",
            "draw:tile(grain, 0, 0, 16, 16, { filter = 'nearest' })",
        ),
    ] {
        let mut turns = String::new();
        for i in 0..32 {
            let a = if i % 2 == 0 { 45 } else { -45 };
            turns += &format!("draw:rotate({a}) {call} ");
        }
        let body = format!(
            "draw:scale(0.002, 1) draw:circle(10, 10, 2, '#ff0000') draw:push_blur(4) {turns} draw:pop()"
        );
        let (_, surfaces) = drawn_at(what, top, &body, [96.0, 72.0], 2.0, None)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(
            surfaces.len() == 1 && surfaces[0].1[0] < 100.0 && surfaces[0].1[1] < 100.0,
            "{what}: {surfaces:?}"
        );
        assert!(
            drawn_at(what, top, &body, [96.0, 72.0], 1.0, None).is_err(),
            "{what}"
        );
    }
}

/// Astra's meter review of round 23's second round, #7: in an opacity of 0
/// GTK draws no rounded clip, and the meter charges none.
#[test]
fn r23b_a_rounded_clip_costs_nothing_in_an_opacity_of_0() {
    let clips = "draw:push_clip(0, 0, 760, 640, 40) draw:pop() ".repeat(200);
    let cost = |opacity: &str, body: &str| {
        charged(
            "hidden-clips",
            &format!("draw:push_opacity({opacity}) {body} draw:pop()"),
            760.0,
            640.0,
        )
        .unwrap()
        .0
    };
    let (hidden, empty, shown) = (cost("0", &clips), cost("0", ""), cost("0.5", &clips));
    assert!(
        hidden <= empty + 1e-9 && shown > hidden + 0.1,
        "{hidden} {empty} {shown}"
    );
}

/// Claude's meter review of round 23's second round, #2: text's box takes
/// in its letter spacing, and marks stacked across a format character (a
/// zero width non-joiner) as the shaper stacks them. 256 W's spaced 2 em at
/// a size of 60 ink 45,713 px in the blur's frame (GTK's process ended in a
/// luminance mask); the meter's box was 15,432. An "a" and 51 acute
/// accents, each after a non-joiner, at a size of 512 under `scale(0.001,
/// 6)` ink 35,852 px high; the meter's was 4,620. Refused (the window's
/// height in the blur's frame cuts both).
#[test]
fn r23b_text_takes_its_spacing_and_marks_across_format_characters() {
    r23_refused(
        "spacing",
        "draw:scale(0.002, 1) draw:rotate(10) draw:push_blur(4) \
         draw:text(string.rep('W', 256), 0, 0, { size = 60, spacing = 2 }, '#ff0000') draw:pop()",
        "46152 x 143",
    );
    r23_refused(
        "marks-across",
        "draw:scale(1, 0.002) draw:rotate(10) draw:push_blur(4) draw:scale(0.001, 6) \
         draw:text('a' .. string.rep('\\u{301}\\u{200C}', 51), 0, 11000, { size = 512 }, '#ff0000') draw:pop()",
        "130 x 35482",
    );
}

/// Claude's meter review of round 23's second round, #3: a rect of no size
/// in a stroked path is a dot to GTK, a contour of lines' its box grows by
/// four widths mitred; the meter grew it by half a width, 5,012 px where
/// GTK's is 40,012 (GTK's process ended in a luminance mask). Refused.
#[test]
fn r23b_a_dot_in_a_stroke_is_boxed_as_gtk_boxes_it() {
    r23_refused(
        "dot",
        &format!(
            "{R23_SQUASH} draw:push_blur(4) draw:scale(5, 0.01) \
             draw:stroke(gmnb.path():rect(4000, 0, 0, 0), 1000, '#ff0000') draw:pop()"
        ),
        "40012 x 92",
    );
}
