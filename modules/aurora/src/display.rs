//! theme.luau's section 6, the display: gradient digits, their glow in
//! the dark, and how a new value arrives (typing, a result, a value
//! replaced, an error). The app lays the value out and hands over its
//! glyphs; this paints them. The same numbers in the same order as the
//! Luau's.

use gmnb_sdk::math::{self, clamp, min, sqrt};
use gmnb_sdk::readout::{self, Change};
use gmnb_sdk::{GradientKind, MaskMode, Paint, Placement, Rgba, draw};

use crate::ease::{out_back, out_cubic, out_quart};
use crate::scheme::{self, WHITE, alpha, mix};

/// How long each kind of change plays for, in seconds.
fn change_time(kind: Change, digits: f64) -> f64 {
    match kind {
        Change::Typing => 0.26,
        Change::Result => 0.5 + digits * 0.028 + 0.35,
        Change::Replace => 0.32,
        Change::Error => 0.5,
    }
}

/// A linear gradient from `from` to `to`.
fn linear(from: [f64; 2], to: [f64; 2], colors: &[Rgba], stops: Option<&[f64]>) -> Paint {
    let place = Placement {
        from,
        to,
        ..Placement::default()
    };
    Paint::gradient(GradientKind::Linear, colors, stops, &place)
}

/// The display's draw hook (theme.luau's `display`).
#[unsafe(no_mangle)]
pub extern "C" fn draw_display(_readout: i64) -> f64 {
    if !readout::shown() {
        return f64::NAN;
    }
    let s = scheme::scheme();
    let n = readout::glyphs(false);
    let digits = n as f64;
    let mut change = readout::change();
    if let Some((kind, age, _)) = change
        && age > change_time(kind, digits)
    {
        change = None;
    }
    let kind = change.map(|c| c.0);
    let t = change.map_or(0.0, |c| c.1);
    let from = change.map_or(1.0, |c| c.2);
    let size = readout::size();

    // An error shakes its head.
    let mut shake = 0.0;
    if kind == Some(Change::Error) {
        let p = min(t / 0.5, 1.0);
        let q = 1.0 - p;
        shake = math::sin(t * 46.0) * 9.0 * (q * q);
    }

    // Replace: the old value drifts up and fades.
    if kind == Some(Change::Replace) && readout::previous().is_some() {
        let p = min(t / 0.22, 1.0);
        draw::save();
        draw::translate(0.0, -14.0 * p);
        draw::push_opacity((1.0 - p) * 0.8);
        for i in 0..readout::glyphs(true) {
            draw::glyph(true, (i + 1) as f64, Paint::color(s.fg));
        }
        draw::pop();
        draw::restore();
    }

    // Where one glyph (`index`, from 1) is in the change being played:
    // how far below its place, how opaque, how large.
    let pose = |index: f64| -> (f64, f64, f64) {
        match kind {
            Some(Change::Typing) if index >= from => {
                // New digits pop in with a little overshoot.
                let p = min(t / 0.26, 1.0);
                (0.0, sqrt(p), 0.55 + 0.45 * out_back(p))
            }
            Some(Change::Result) => {
                // The number rises in as a wave, left to right.
                let p = clamp((t - (index - 1.0) * 0.028) / 0.5, 0.0, 1.0);
                let e = out_quart(p);
                ((1.0 - e) * size * 0.45, e, 1.0)
            }
            Some(Change::Replace) => {
                let e = out_cubic(min(t / 0.32, 1.0));
                ((1.0 - e) * 12.0, e, 1.0)
            }
            _ => (0.0, 1.0, 1.0),
        }
    };

    let glyphs = |color: Rgba| {
        for i in 0..n {
            let index = (i + 1) as f64;
            let (dy, opacity, scale) = pose(index);
            if opacity > 0.001 {
                let [x, y, w, h] = readout::glyph(false, i);
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                draw::save();
                draw::translate(cx + shake, cy + dy);
                draw::scale(scale);
                draw::translate(-cx, -cy);
                draw::glyph(false, index, Paint::color(alpha(color, opacity)));
                draw::restore();
            }
        }
    };

    let error = readout::error();
    // A glow in the dark: the digits again, blurred, in the accent (or in
    // the error's colour).
    if s.dark && n > 0 {
        draw::push_blur(size * 0.30);
        glyphs(alpha(if error { s.danger } else { s.accent }, 0.42));
        draw::pop();
    }

    // The digits are a window onto a gradient: text colour at the top,
    // leaning to the accent at the bottom (or to the error's, in error).
    let top = if error { alpha(s.fg, 0.92) } else { s.fg };
    let bottom = if error {
        s.danger
    } else {
        mix(s.fg, s.accent, if s.dark { 0.55 } else { 0.45 })
    };
    let [bx, by, bw, bh] = readout::band();
    draw::push_mask(MaskMode::Alpha);
    glyphs(WHITE);
    draw::pop();
    draw::rect(
        bx,
        by,
        bw,
        bh,
        linear(
            [0.0, by],
            [0.0, by + bh],
            &[top, bottom],
            Some(&[0.15, 1.0]),
        ),
    );
    if kind == Some(Change::Result) {
        // A band of light sweeps across once the wave has landed.
        let p = clamp((t - (0.25 + digits * 0.028)) / 0.55, 0.0, 1.0);
        if p > 0.0 && p < 1.0 {
            let [rx, _, rw, _] = readout::rect();
            let x = rx - 80.0 + (rw + 160.0) * p - 70.0;
            let colors = [alpha(s.hot_a, 0.0), alpha(WHITE, 0.95), alpha(s.hot_b, 0.0)];
            draw::rect(
                x,
                by,
                140.0,
                bh,
                linear([x, by], [x + 140.0, by + bh * 0.4], &colors, None),
            );
        }
    }
    draw::pop();

    if change.is_some() { 0.0 } else { f64::NAN }
}
