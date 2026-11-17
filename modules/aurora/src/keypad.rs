//! theme.luau's section 5, the keypad: ripples where a key was pressed,
//! the light that follows the pointer, and the cascade (`place`) that
//! springs the keys in whenever a keypad comes into view. The same numbers
//! in the same order as the Luau's.

use gmnb_sdk::frame::{self, Event, KeyKind, Kind, Page, Source};
use gmnb_sdk::keys::{self, Cell};
use gmnb_sdk::math::{self, clamp, max, sqrt};
use gmnb_sdk::{GradientKind, Paint, Path, Placement, draw};

use crate::ease::{out_back, out_cubic};
use crate::scheme::{self, WHITE, alpha};

const RIPPLE_LIFE: f64 = 0.55;
/// How long a pressed key takes to spring back to its size (`keys.transition`
/// in the style), in seconds.
const SPRING_BACK: f64 = 0.32;
/// The cascade: each diagonal starts this much later, and takes this long.
const CASCADE_STEP: f64 = 0.022;
const CASCADE_TIME: f64 = 0.46;
/// How far the pointer's light reaches.
const REVEAL_RADIUS: f64 = 120.0;
/// The keys' corner radius (section 3's `KEY_RADIUS`).
const KEY_RADIUS: f64 = 14.0;

/// `math.clamp(v, lo, hi)` where the bounds aren't constants: Luau raises
/// an error unless `lo <= hi` (the hook fails), and so does this (a trap).
fn clamp_checked(v: f64, lo: f64, hi: f64) -> f64 {
    if !(lo <= hi) {
        core::arch::wasm32::unreachable();
    }
    clamp(v, lo, hi)
}

/// `newest(frame.events, "show")`.
fn newest_show() -> Option<Event> {
    (0..frame::events())
        .rev()
        .map(|i| Event(i as i32))
        .find(|e| e.kind() == Some(Kind::Show))
}

/// Keys spring in along the diagonals whenever a keypad comes into view
/// (theme.luau's `place`).
#[unsafe(no_mangle)]
pub extern "C" fn place_keypad(cell: i32) -> i32 {
    let Some(show) = newest_show() else {
        return 0;
    };
    let key = Cell(cell);
    let p = clamp(
        (show.age() - (key.row() + key.col()) * CASCADE_STEP) / CASCADE_TIME,
        0.0,
        1.0,
    );
    if p >= 1.0 {
        return 0;
    }
    if p <= 0.0 {
        return crate::give(|e| {
            e.table().key("opacity").number(0.0).end();
        });
    }
    let rise = out_cubic(p);
    let (dy, scale) = ((1.0 - rise) * 16.0, 0.86 + 0.14 * out_back(p));
    crate::give(|e| {
        e.table()
            .key("dy")
            .number(dy)
            .key("scale")
            .number(scale)
            .key("opacity")
            .number(rise)
            .end();
    })
}

/// A ripple's press: a press of a key, not on the graph's page, younger
/// than a ripple lives.
fn rippling(e: Event) -> bool {
    e.kind() == Some(Kind::Press)
        && e.source() == Some(Source::Key)
        && e.key_kind().is_some()
        && e.page() != Some(Page::Graphing)
        && e.age() < RIPPLE_LIFE
}

/// `springing[id]`: what the last ripple's press of key `id` wrote there
/// (whether it is still springing back), `None` if none did.
fn springing(id: f64) -> Option<bool> {
    (0..frame::events())
        .rev()
        .map(|i| Event(i as i32))
        .find(|e| rippling(*e) && e.key_id() == Some(id))
        .map(|e| e.age() < SPRING_BACK)
}

/// A radial gradient about `center`.
fn radial(
    center: [f64; 2],
    radius: f64,
    colors: &[gmnb_sdk::Rgba],
    stops: Option<&[f64]>,
) -> Paint {
    let place = Placement {
        center,
        radius,
        ..Placement::default()
    };
    Paint::gradient(GradientKind::Radial, colors, stops, &place)
}

/// The keypad's draw hook (theme.luau's `keypad`).
#[unsafe(no_mangle)]
pub extern "C" fn draw_keypad(_pad: i64) -> f64 {
    let s = scheme::scheme();
    let n = keys::count();
    let glint = if s.dark { WHITE } else { s.accent };
    let mut busy = false;

    // `place` is moving keys for as long as the cascade runs.
    if let Some(show) = newest_show() {
        let mut last = 0.0;
        for i in 0..n {
            let k = Cell(i as i32);
            last = max(last, k.row() + k.col());
        }
        busy = show.age() <= last * CASCADE_STEP + CASCADE_TIME;
    }

    // Ripples spread from where a key was pressed, and stay inside it.
    for i in 0..frame::events() {
        let e = Event(i as i32);
        if !rippling(e) {
            continue;
        }
        busy = true;
        let life = e.age() / RIPPLE_LIFE;
        let [x, y, w, h] = e.rect();
        let reach = sqrt(w * w + h * h) * 1.1;
        let a = math::pow(1.0 - life, 1.4) * if s.dark { 0.26 } else { 0.30 };
        let color = if e.key_kind() == Some(KeyKind::Equals) {
            s.on_hot
        } else {
            glint
        };
        draw::push_clip_round(x, y, w, h, KEY_RADIUS);
        let colors = [
            alpha(color, a * 0.4),
            alpha(color, a * 0.7),
            alpha(color, a),
            alpha(color, 0.0),
        ];
        let paint = radial(
            [e.x(), e.y()],
            6.0 + out_cubic(life) * reach,
            &colors,
            Some(&[0.0, 0.6, 0.88, 1.0]),
        );
        draw::rect(x, y, w, h, paint);
        draw::pop();
    }

    // Reveal: the borders of the keys near the pointer catch its light,
    // and the key under it glows.
    if let Some((px, py)) = frame::pointer() {
        let border = if s.dark { 0.55 } else { 0.75 };
        let glow = if s.dark { 0.12 } else { 0.16 };
        for i in 0..n {
            let k = Cell(i as i32);
            let [x, y, w, h] = k.rect();
            let nx = clamp_checked(px, x, x + w);
            let ny = clamp_checked(py, y, y + h);
            let (dx, dy) = (px - nx, py - ny);
            let away = sqrt(dx * dx + dy * dy);
            // (Not a key that is pressed or springing back. Worked out
            // only where it decides: it draws nothing.)
            if k.enabled()
                && away <= REVEAL_RADIUS
                && !(k.pressed() || k.id().is_some_and(|id| springing(id) == Some(true)))
            {
                let mut outline = Path::new();
                outline.rounded_rect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, KEY_RADIUS - 0.5);
                let colors = [
                    alpha(glint, border),
                    alpha(glint, border * 0.3),
                    alpha(glint, 0.0),
                ];
                let paint = radial([px, py], REVEAL_RADIUS, &colors, Some(&[0.0, 0.55, 1.0]));
                draw::stroke(&outline, 1.25, paint);
                if away == 0.0 {
                    draw::push_clip_round(x, y, w, h, KEY_RADIUS);
                    let colors = [alpha(glint, glow), alpha(glint, 0.0)];
                    let paint = radial([px, py], max(w, h) * 0.95, &colors, None);
                    draw::rect(x, y, w, h, paint);
                    draw::pop();
                }
            }
        }
    }

    if busy { 0.0 } else { f64::NAN }
}
