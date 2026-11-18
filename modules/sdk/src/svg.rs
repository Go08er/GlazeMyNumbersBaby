//! SVG path data in a [`Path`] (`gmnb.svg_path`).
use crate::Path;
use crate::imports as host;

/// SVG path data the host has checked (`gmnb.svg_path(d)`): the commands
/// of the SVG grammar, no point further than 10^6 from the origin nor an
/// arc's radius larger (else the host refuses: the hook's failure). Kept by
/// the host for this start of the module: 1,024 paths and 1 MiB of text at
/// most, the same text the same path. After a restart ask again: an
/// earlier start's is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Svg(pub i32);

impl Svg {
    pub fn new(d: &str) -> Svg {
        Svg(unsafe { host::svg_path(d.as_ptr(), d.len()) })
    }
}

impl Path {
    /// The SVG path's segments, here in the path (as `gmnb.svg_path(d)`
    /// starts a Luau path): it may come before or after the builder's.
    pub fn svg(&mut self, svg: Svg) -> &mut Path {
        self.put(&[9.0, f64::from(svg.0)])
    }
}
