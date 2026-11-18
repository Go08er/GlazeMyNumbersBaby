//! Pictures from the theme's folder and pictures it fills (`gmnb.image`,
//! `gmnb.animation`, `gmnb.pixels`), as [`Picture`]s: the theme's own
//! pictures, kept for its life. Asked for again (the same file, the same
//! size) a picture is the same one at no cost, so a module started afresh
//! asks again and gets the same.
//!
//! A file is read and its header looked at when it is asked for (inside
//! the hook's time); its pixels are decoded when it is first drawn, never in
//! a hook. A file is only ever one of the theme's folder: a path that leads
//! out of it (`..`, an absolute path, a link), a file that isn't there or
//! isn't a picture, one past the counts (16 images, 4 animations, 4
//! pictures to fill) or the 32 MiB decoded is no picture (`None`), with a
//! note in Settings, as Luau's call has it.
use crate::Picture;
use crate::imports as host;

impl Picture {
    fn of(id: i32) -> Option<Picture> {
        (id > 0).then_some(Picture(id))
    }

    /// `gmnb.image(file)`: a still PNG, JPEG, WebP or GIF (its first frame),
    /// by its path in the theme's folder.
    pub fn image(file: &str) -> Option<Picture> {
        Picture::of(unsafe { host::image_load(file.as_ptr(), file.len()) })
    }

    /// `gmnb.animation(file)`: a GIF, animated PNG or animated WebP (a
    /// silent video loop), drawn with [`crate::drawing::image_at`] or
    /// [`crate::draw::image`] (the frame due on the layer's clock).
    pub fn animation(file: &str) -> Option<Picture> {
        Picture::of(unsafe { host::animation_load(file.as_ptr(), file.len()) })
    }

    /// `gmnb.pixels(width, height)`: a picture the theme fills, 1 to 512
    /// pixels a side (more: `None`), transparent until set. A width or height
    /// of 0, or past 65,536, the host refuses.
    pub fn pixels(width: u32, height: u32) -> Option<Picture> {
        Picture::of(unsafe { host::pixels_new(f64::from(width), f64::from(height)) })
    }

    /// `pixels:set(buffer)`: `rgba` (width × height × 4 bytes, each pixel red,
    /// green, blue, opacity, not premultiplied, rows from the top) becomes
    /// the picture. `false`, changing nothing: changed too recently (30 times
    /// a second at most; the layer is drawn once more when it can be), or
    /// not taken (the wrong size, or not a picture the theme fills: noted).
    /// The same bytes again change nothing and cost nothing.
    pub fn set(self, rgba: &[u8]) -> bool {
        unsafe { host::pixels_set(self.0, rgba.as_ptr(), rgba.len()) == 1 }
    }

    fn number(self, field: i32) -> f64 {
        unsafe { host::picture_number(self.0, field) }
    }

    /// Its width in pixels (a module's picture: the version this layer would
    /// draw; 0 before any take).
    pub fn width(self) -> f64 {
        self.number(0)
    }

    pub fn height(self) -> f64 {
        self.number(1)
    }

    /// An animation's frames, and how long one pass takes in seconds.
    pub fn frames(self) -> Option<f64> {
        let n = self.number(2);
        (!n.is_nan()).then_some(n)
    }

    pub fn duration(self) -> Option<f64> {
        let n = self.number(3);
        (!n.is_nan()).then_some(n)
    }
}
