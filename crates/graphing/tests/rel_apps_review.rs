//! Review of part 8 (how the apps draw the plotter): the apps say of a plot
//! with `has_missing_data` that not everything is drawn, so an ordinary
//! curve that is drawn whole mustn't have it.

use graphing::plot::{PlotOptions, Relations};
use graphing::{Graph, Viewport};

/// A quotient with a removable hole is drawn whole, its hole as an open
/// circle: beside the hole a continuous piece of exactly a pixel is no more
/// missing than one under a pixel is.
#[test]
fn a_curve_drawn_whole_beside_its_hole_misses_nothing() {
    let mut missing = Vec::new();
    for (w, h) in [(760.0, 700.0), (1280.0, 800.0)] {
        for text in [
            "y=(x^2-1)/(x-1)",
            "y=x/x",
            "y=abs(x)/x",
            "y=sin(x)/x",
            "y=(e^x-1)/x",
            "y=ln(1+x)/x",
        ] {
            let mut g = Graph::new();
            g.add_equation(text);
            let plot = &g.plot(&Viewport::default_for_size(w, h))[0].plot;
            if plot.has_missing_data {
                missing.push(format!("{text} at {w}x{h}"));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

/// Nor does it anywhere the hole falls among the pixels: zoomed in and out
/// (by steps that aren't powers of 2), panned by parts of a pixel, and with
/// the hole at the edge or outside of the view. (With relations proven, as
/// above with them sampled.)
#[test]
fn nor_wherever_the_hole_falls_among_the_pixels() {
    let mut missing = Vec::new();
    for text in [
        "y=sin(x)/x",
        "y=tan(x)/x",
        "y=(e^x-1)/x",
        "y=x/x",
        "y=abs(x)/x",
        "x=sin(y)/y",
        "y<sin(x)/x",
    ] {
        let mut g = Graph::new();
        g.add_equation(text);
        let relations = Relations::Proven;
        g.set_plot_options(PlotOptions {
            relations,
            ..*g.plot_options()
        });
        for zoom in [0.03, 0.21, 0.5, 0.77, 1.0, 1.3, 2.9] {
            for (dx, dy) in [
                (0.0, 0.0),
                (0.5, 0.25),
                (17.3, 3.1),
                (-31.9, 40.0),
                (379.6, 349.7),
                (500.0, -20.0),
            ] {
                let mut vp = Viewport::default_for_size(760.0, 700.0);
                vp.zoom_about_pixel(380.0, 350.0, zoom);
                vp.pan_pixels(dx, dy);
                if g.plot(&vp)[0].plot.has_missing_data {
                    missing.push(format!("{text} at {zoom} and {dx}, {dy}"));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}
