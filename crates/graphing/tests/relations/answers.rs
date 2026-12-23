//! A plot against the known answers of its relation: no MPFR is asked.

use super::judge::Drawing;
use super::list::Case;
use graphing::{Plot, Point, Viewport};
use std::f64::consts::PI;

/// What is wrong with a plot, by the known answers.
pub fn wrong(c: &Case, plot: &Plot, vp: &Viewport) -> Vec<String> {
    let d = Drawing::new(plot, vp);
    let mut out = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            out.push(what);
        }
    };
    let px = vp.x_per_px();
    let (filled, unknown) = d.areas_px();
    if let Some(length) = c.length {
        // Within half a percent and four pixels (the ends at the edge of
        // the picture, a dot for a point). A curve crosses an unknown cell
        // of 1/16 of a pixel in at most 23 times its area.
        let (drawn, slack) = (d.length(), 0.005 * length + 4.0 * px);
        let hidden = 23.0 * unknown * px;
        check(
            drawn <= length + slack && drawn + hidden >= length - slack,
            format!("{drawn} long, not {length}"),
        );
        check(
            c.area.is_some() || filled == 0.0,
            format!("{filled} pixels filled of a curve"),
        );
    }
    if let Some(area) = c.area {
        // Within a quarter pixel all along its edge (the fill's tolerance):
        // the line drawn, or the least edge such an area can have.
        let area_px = area / (px * vp.y_per_px());
        let edge = (2.0 * (PI * area_px).sqrt()).max(d.length() / px);
        let slack = 0.25 * edge + 1.0;
        check(
            filled <= area_px + slack && filled + unknown >= area_px - slack,
            format!("{filled} pixels filled and {unknown} unknown, not {area_px}"),
        );
    }
    if let Some(n) = c.pieces {
        let seen = d.pieces();
        check(seen == n, format!("{seen} pieces, not {n}"));
    }
    if c.smooth {
        let n = d.crossings();
        check(
            n == 0,
            format!("lines cross in {n} places, and nothing does"),
        );
    }
    for q in c.on {
        let p = Point::new(q.0, q.1);
        check(d.covers(p), format!("{q:?} is on it, but isn't drawn"));
    }
    for q in c.off {
        let p = Point::new(q.0, q.1);
        check(!d.claims(p), format!("{q:?} is off it, but is drawn"));
    }
    out
}
