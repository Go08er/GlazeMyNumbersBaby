//! The SDK's tour: a background that calls each of the SDK's wrappers for
//! the rest of what a Luau theme can call, once, with numbers a Luau twin
//! (the theme checks' sdk_tour.rs, outside the repo) gives its own calls. What the
//! host gives back is drawn (a number as a size, a colour as a paint, text
//! as text) so the two frames compare op for op. A `style` reads `ctx.base`
//! and a `sound` makes a sound, where themes do; their values compare too.
#![no_std]

use core::cell::UnsafeCell;

use gmnb_sdk::base::{self, Style};
use gmnb_sdk::drawing::{self as draw, Blend, Cap, Font, Join, Rule, Shadow, Stroke};
use gmnb_sdk::value::Encoder;
use gmnb_sdk::{
    Filter, Paint, Path, Picture, Rgba, Svg, app, colors, ease, frame, give_any, sounds,
};

#[allow(dead_code)]
mod table;

include!(concat!(env!("OUT_DIR"), "/theme.rs"));

struct Global<T>(UnsafeCell<T>);
// SAFETY: a module runs on one thread, one call at a time.
unsafe impl<T> Sync for Global<T> {}

/// Where `sound`'s value, which is never longer, is written for the host.
/// (`style`'s is given with `give_any`, which takes one of any size.)
static GIVEN: Global<[u8; 2048]> = Global(UnsafeCell::new([0; 2048]));

fn give(write: impl FnOnce(&mut Encoder)) -> i32 {
    // SAFETY: one call at a time; the host reads it before the next.
    gmnb_sdk::give(unsafe { &mut *GIVEN.0.get() }, write)
}

/// `style(ctx)`, from `ctx.base`.
#[unsafe(no_mangle)]
pub extern "C" fn style() -> i32 {
    let c = base::colors();
    let lift = colors::mix(c.surface, colors::WHITE, colors::luminance(c.bg));
    let (radius, card) = (
        base::radius() * 2.0,
        base::card_radius() + base::row_radius(),
    );
    let (size, weight) = (base::size(Style::Title) + 2.0, base::weight(Style::Strong));
    give_any(|e| {
        e.table();
        e.key("colors").table().key("surface");
        draw::write_color(e, lift);
        e.key("accent");
        draw::write_color(e, c.series[2]);
        e.end();
        e.key("shape")
            .table()
            .key("radius")
            .number(radius)
            .key("card_radius")
            .number(card)
            .end();
        e.key("text")
            .table()
            .key("title")
            .table()
            .key("size")
            .number(size)
            .key("weight")
            .number(weight)
            .end()
            .end();
        e.end();
    })
}

/// `sound(event, ctx)`: a sound made in the hook, played at the event's
/// place across the window.
#[unsafe(no_mangle)]
pub extern "C" fn sound() -> i32 {
    let chime = sounds::synth(|e: &mut Encoder| {
        e.table()
            .key("layers")
            .list()
            .table()
            .key("wave")
            .str("sine")
            .key("freq")
            .str("A5")
            .end()
            .end()
            .end();
    });
    let pan = frame::Event(0).pan();
    give(|e| {
        e.table().key("sound");
        chime.write(e);
        e.key("volume").number(0.5).key("pan").number(pan).end();
    })
}

/// A rectangle at row `y`, column `x`, of size `w` × `h`: how a number
/// the host gave is drawn.
fn number(x: f64, y: f64, w: f64, h: f64) {
    draw::rect(x, y, w, h, Paint::color(colors::WHITE));
}

#[unsafe(no_mangle)]
pub extern "C" fn draw_background() -> f64 {
    let red = Rgba::new(1.0, 0.25, 0.0, 0.5);
    let (r, w) = (Paint::color(red), Paint::color(colors::WHITE));

    // Shapes and groups.
    draw::rounded_rect(1.5, 2.5, 40.0, 30.0, 6.0, r);
    draw::rounded_rect4(10.0, 0.0, 80.0, 20.0, [1.0, 2.5, 3.0, 40.0], w);
    draw::border(5.0, 6.0, 70.0, 40.0, [1.0, 2.0, 3.0, 4.0], 2.0, red);
    let shadow = Shadow {
        x: 2.0,
        y: 3.0,
        blur: 8.0,
        spread: 1.0,
        color: Rgba::new(0.0, 0.0, 0.0, 0.5),
        inset: false,
    };
    draw::shadow(10.0, 10.0, 50.0, 30.0, [6.0; 4], &shadow);
    let inset = Shadow {
        blur: 4.5,
        inset: true,
        ..Shadow::new(red)
    };
    draw::push_shadow(&[shadow, inset]);
    draw::rect(0.0, 0.0, 20.0, 20.0, r);
    draw::pop();
    draw::push_blend(Blend::Screen);
    draw::rect(0.0, 0.0, 9.0, 9.0, r);
    draw::pop();
    draw::rect(1.0, 1.0, 5.0, 5.0, w);
    draw::pop();
    draw::save();
    draw::rotate(30.0);
    draw::rect(0.0, 0.0, 4.0, 4.0, w);
    draw::restore();

    // Paths: SVG data and the builder's segments in one.
    let mut path = Path::new();
    path.svg(Svg::new("M6 12.5h12 l-3 4 z"))
        .line_to(5.0, 5.0)
        .circle(20.0, 20.0, 4.0);
    draw::fill(&path, r, Rule::EvenOdd);
    let stroke = Stroke {
        width: 2.5,
        cap: Cap::Round,
        join: Join::Bevel,
        dash: &[4.0, 2.0],
        dash_offset: 1.0,
    };
    draw::stroke_with(&path, &stroke, w);
    draw::stroke_with(&path, &Stroke::width(1.0), r);

    // Text.
    let font = Font {
        family: &["Inter", "DejaVu Sans"],
        size: Some(20.0),
        weight: Some(700.0),
        italic: Some(true),
        spacing: Some(0.05),
        features: Some(&["tnum"]),
        variations: Some(&[("opsz", 24.0)]),
    };
    draw::text("Hello", 3.0, 4.0, None, r);
    draw::text("1 234", 10.0, 60.0, Some(&font), w);
    let (tw, th) = draw::text_size("1 234", Some(&font));
    number(0.0, 70.0, tw, th);
    let (tw, th) = draw::text_size("Hello", None);
    number(1.0, 70.0, tw, th);

    // Colours.
    number(0.0, 80.0, colors::luminance(red), 1.0);
    number(
        1.0,
        80.0,
        colors::worst_contrast(red, &[colors::WHITE, colors::BLACK, red]),
        1.0,
    );
    let b = colors::base(true, Some(red));
    for (i, c) in [b.bg, b.fg, b.accent, b.accent_text, b.danger, b.series[3]]
        .into_iter()
        .enumerate()
    {
        draw::rect(i as f64, 81.0, 1.0, 1.0, Paint::color(c));
    }
    let lit = colors::base(false, None);
    draw::rect(0.0, 82.0, 1.0, 1.0, Paint::color(lit.on_accent));
    draw::rect(1.0, 82.0, 1.0, 1.0, Paint::color(colors::TRANSPARENT));
    number(2.0, 82.0, colors::TEXT_CONTRAST, colors::UI_CONTRAST);

    // ctx.base.
    let c = base::colors();
    draw::rect(0.0, 84.0, 1.0, 1.0, Paint::color(c.fg));
    draw::rect(1.0, 84.0, 1.0, 1.0, Paint::color(c.series[5]));
    draw::rect(2.0, 84.0, 1.0, 1.0, Paint::color(base::text_scrim()));
    number(3.0, 84.0, base::radius(), base::row_radius());
    number(4.0, 84.0, base::card_radius(), 1.0);
    number(
        5.0,
        84.0,
        base::size(Style::Title),
        base::weight(Style::Strong),
    );
    let mut buf = [0u8; 64];
    if let Some(family) = base::family(Style::Body, 0, &mut buf) {
        draw::text(family, 0.0, 86.0, None, w);
    }

    // Easing, and the app.
    let eases = [
        ease::linear(0.3),
        ease::in_quad(0.3),
        ease::out_quad(0.3),
        ease::in_out_quad(0.3),
        ease::in_out_quad(0.7),
        ease::in_cubic(0.3),
        ease::out_cubic(0.3),
        ease::in_out_cubic(0.3),
        ease::in_out_cubic(0.7),
        ease::out_quart(0.3),
        ease::out_back(0.6),
    ];
    for (i, e) in eases.into_iter().enumerate() {
        number(i as f64, 88.0, e, 1.0);
    }
    number(0.0, 89.0, f64::from(app::api()), 1.0);
    app::warn("the tour was here");

    // Pictures.
    if let Some(image) = Picture::image("still.png") {
        draw::image(
            image,
            0.0,
            0.0,
            image.width(),
            image.height(),
            Filter::Default,
        );
    }
    if let Some(anim) = Picture::animation("anim.gif") {
        draw::image_at(
            anim,
            0.0,
            0.0,
            20.0,
            20.0,
            Filter::Linear,
            Some(0.05),
            false,
        );
        draw::image_at(anim, 0.0, 0.0, 20.0, 20.0, Filter::Default, None, true);
        number(
            0.0,
            90.0,
            anim.frames().unwrap_or(-1.0),
            anim.duration().unwrap_or(-1.0),
        );
    }
    number(
        1.0,
        90.0,
        Picture::image("missing.png").map_or(-1.0, |p| p.width()),
        1.0,
    );
    if let Some(pixels) = Picture::pixels(2, 2) {
        let rgba = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
        ];
        number(2.0, 90.0, f64::from(u8::from(pixels.set(&rgba))), 1.0);
        number(3.0, 90.0, pixels.width(), pixels.height());
        draw::image(pixels, 0.0, 0.0, 4.0, 4.0, Filter::Nearest);
    }

    // Sounds made in a hook.
    let synth = sounds::synth(|e: &mut Encoder| {
        e.table()
            .key("layers")
            .list()
            .table()
            .key("wave")
            .str("triangle")
            .key("freq")
            .str("A4")
            .end()
            .end()
            .end();
    });
    let file = sounds::file("tick.wav", Some(0.5));
    number(0.0, 92.0, f64::from(synth.0), f64::from(file.0));
    f64::NAN
}
