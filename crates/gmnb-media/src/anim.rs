//! An animation's timeline: when each frame starts, read from the file
//! without decoding a pixel (docs/theming-media.md, "Animated
//! pictures").

use std::io::Cursor;

use crate::sniff::{Format, check_size, png_chunks, probe};
use crate::stream::webp_frames;
use crate::{Bytes, Error, broken, shielded};

/// The shortest a frame is shown: no frame's delay is shorter, once one
/// under [`SHORTEST`] is taken as [`SHORT_BECOMES`]. (0.3 showed at most
/// 30 frames a second; 0.4, round 23, as many as the file asks for,
/// which is never more than 50.) It is the frame's, read from the file;
/// the wait for the next frame is the time left until it starts, however
/// little that is.
pub const MIN_SHOWN: f64 = SHORTEST;

/// A delay shorter than this (in GIFs usually a mistake for "as fast as
/// possible") is taken as [`SHORT_BECOMES`], as browsers do.
const SHORTEST: f64 = 0.02;
const SHORT_BECOMES: f64 = 0.1;

/// When each frame of an animation starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub format: Format,
    /// The canvas, in pixels.
    pub width: u32,
    pub height: u32,
    /// Each frame's start, in seconds from the start of a pass.
    starts: Vec<f64>,
    /// One pass, in seconds. 0 for a still (one frame with no delay of
    /// its own).
    pub duration: f64,
}

/// A frame's delay as it is played: as long as the file says (0.3 held a
/// frame to 10 s at most; 0.4, round 23, to what its format can say: a
/// GIF's to 655 s, a WebP's or an animated PNG's to some hours).
fn delay(seconds: f64) -> f64 {
    // (Not a number is no delay at all.)
    if seconds.is_nan() || seconds < SHORTEST {
        SHORT_BECOMES
    } else {
        seconds
    }
}

impl Timeline {
    /// A timeline of frames with these delays, in seconds as the file
    /// gives them.
    fn new(format: Format, width: u32, height: u32, delays: &[f64]) -> Timeline {
        let mut starts = Vec::with_capacity(delays.len());
        let mut at = 0.0;
        for d in delays {
            starts.push(at);
            at += delay(*d);
        }
        Timeline {
            format,
            width,
            height,
            starts,
            duration: if delays.len() > 1 { at } else { 0.0 },
        }
    }

    /// A still: one frame.
    fn still(format: Format, width: u32, height: u32) -> Timeline {
        Timeline {
            format,
            width,
            height,
            starts: vec![0.0],
            duration: 0.0,
        }
    }

    /// For tests of the clock: frames with these delays.
    pub fn of_delays(format: Format, width: u32, height: u32, delays: &[f64]) -> Timeline {
        Timeline::new(format, width, height, delays)
    }

    pub fn frames(&self) -> u32 {
        // (Never cut: a walk past `u32`'s frames is refused, `counted`.)
        self.starts.len() as u32
    }

    /// Whether it moves at all.
    pub fn moves(&self) -> bool {
        self.starts.len() > 1
    }

    /// When frame `i` starts, in seconds from the start of a pass.
    pub fn start(&self, i: u32) -> f64 {
        self.starts.get(i as usize).copied().unwrap_or(0.0)
    }

    /// The mean time a frame is shown, in seconds.
    pub fn mean_delay(&self) -> f64 {
        if self.moves() {
            self.duration / self.starts.len() as f64
        } else {
            0.0
        }
    }

    /// Where in a pass `position` (seconds) is: wrapped around when
    /// `looped`, else held at the ends.
    fn within(&self, position: f64, looped: bool) -> f64 {
        if !self.moves() || !position.is_finite() {
            return 0.0;
        }
        if looped {
            position.rem_euclid(self.duration)
        } else {
            position.clamp(0.0, self.duration)
        }
    }

    /// The frame due at `position`: the last one whose start is at or
    /// before it. Past the end, `looped` wraps around; otherwise the last
    /// frame is held.
    pub fn frame_at(&self, position: f64, looped: bool) -> u32 {
        let p = self.within(position, looped);
        // The first start after `p`, less one.
        let after = self.starts.partition_point(|s| *s <= p);
        (after.max(1) - 1) as u32
    }

    /// Seconds from `position` (on a looping clock) until the next frame
    /// is due: the start of the frame after the one showing. `None` for a
    /// still.
    pub fn next_due(&self, position: f64) -> Option<f64> {
        if !self.moves() {
            return None;
        }
        let p = self.within(position, true);
        let next = self.frame_at(p, true) as usize + 1;
        let start = self.starts.get(next).copied().unwrap_or(self.duration);
        Some(start - p)
    }

    /// Seconds from `position` (on a looping clock) until the frame after
    /// `frame` starts: when a layer that shows `frame` at `position` is to
    /// be drawn again. `None` for a still.
    ///
    /// (`frame` is the caller's choice: the one due at `position`, or a
    /// clock that wakes a hair before a frame's start may show that frame
    /// already, the first of the next pass at the loop's end.)
    ///
    /// The wait is the time left, however little: a layer is drawn when
    /// its frame comes due, which is the display's first frame from then
    /// on (`sched::Clock`). Raised to [`MIN_SHOWN`], a 50-a-second
    /// animation on a 60 Hz display skipped the same two frames of five
    /// on every pass.
    pub fn due_after(&self, frame: u32, position: f64) -> Option<f64> {
        if !self.moves() {
            return None;
        }
        let p = self.within(position, true);
        let next = frame as usize + 1;
        let start = self.starts.get(next).copied().unwrap_or(self.duration);
        let mut wait = start - p;
        // A frame whose successor has started already is of the pass after
        // the one `position` is still in the last moments of.
        if wait < 0.0 {
            wait += self.duration;
        }
        Some(wait)
    }

    /// The frame that follows `i`, the first again after the last.
    pub fn after(&self, i: u32) -> u32 {
        if i + 1 >= self.frames() { 0 } else { i + 1 }
    }
}

fn be16(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Whether `delays` can take one more frame: a frame's number is a `u32`
/// (the player's, a draw's), and a walk past that is refused.
fn counted(delays: &[f64]) -> Result<(), Error> {
    if u32::try_from(delays.len()).is_ok_and(|n| n < u32::MAX) {
        Ok(())
    } else {
        Err(Error::Frames { max: u32::MAX })
    }
}

/// A GIF's frames, by its decoder with frame decoding skipped. (The walk
/// is the file's: 8 MiB of blocks of a byte or two took it 60 to 90 ms.)
fn gif(bytes: &Bytes, width: u32, height: u32) -> Result<Timeline, Error> {
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    // (No limit of its own: the crate's default is 50 MB.)
    options.set_memory_limit(gif::MemoryLimit::Unlimited);
    let mut decoder = options
        .read_info(Cursor::new(bytes.clone()))
        .map_err(broken)?;
    let mut delays = Vec::new();
    while let Some(frame) = decoder.next_frame_info().map_err(broken)? {
        counted(&delays)?;
        // Hundredths of a second.
        delays.push(f64::from(frame.delay) / 100.0);
    }
    if delays.is_empty() {
        return Err(broken("the GIF file has no picture"));
    }
    Ok(Timeline::new(Format::Gif, width, height, &delays))
}

/// An animated PNG's frames, by its `fcTL` chunks: nothing is inflated.
fn apng(bytes: &[u8], width: u32, height: u32) -> Result<Timeline, Error> {
    let mut delays = Vec::new();
    let mut announced = None;
    for (kind, body, len) in png_chunks(bytes) {
        match &kind {
            b"acTL" if len >= 8 => announced = Some(be32(bytes, body)),
            b"fcTL" if len >= 26 => {
                counted(&delays)?;
                let (num, den) = (be16(bytes, body + 20), be16(bytes, body + 22));
                // A denominator of 0 is 100.
                delays.push(f64::from(num) / f64::from(if den == 0 { 100 } else { den }));
            }
            b"IEND" => break,
            _ => {}
        }
    }
    // The decoder goes by what `acTL` announces: a file that announces
    // other than it holds would end early or late.
    if announced != Some(delays.len() as u32) || delays.is_empty() {
        return Err(broken(
            "the animated PNG doesn't hold the frames it announces",
        ));
    }
    Ok(Timeline::new(Format::Png, width, height, &delays))
}

/// An animated WebP's frames, by its `ANMF` chunks.
fn webp(bytes: &Bytes, width: u32, height: u32) -> Result<Timeline, Error> {
    let frames = webp_frames(bytes);
    // Milliseconds.
    let mut delays = Vec::with_capacity(frames.len());
    for f in &frames {
        counted(&delays)?;
        delays.push(f64::from(f.duration) / 1000.0);
    }
    // The decoder walks the file its own way: both must find the same.
    let decoder = image_webp::WebPDecoder::new(Cursor::new(bytes.clone())).map_err(broken)?;
    if !decoder.is_animated()
        || decoder.num_frames() as usize != delays.len()
        || decoder.dimensions() != (width, height)
        || delays.is_empty()
    {
        return Err(broken(
            "the animated WebP doesn't hold the frames it announces",
        ));
    }
    Ok(Timeline::new(Format::Webp, width, height, &delays))
}

/// Opens an animation: its kind by its first bytes, its canvas from its
/// header (one of no size is refused), and its timeline by a walk that
/// decodes no pixel.
///
/// A GIF, a PNG with an `acTL` chunk before its `IDAT`, or a WebP with
/// the animation flag. A still PNG, WebP or GIF is an animation of one
/// frame. A JPEG is refused.
pub fn open(bytes: &Bytes) -> Result<Timeline, Error> {
    let info = probe(bytes)?;
    if info.format == Format::Jpeg {
        return Err(Error::NotAnimation(info.format));
    }
    check_size(&info)?;
    let (w, h) = (info.width, info.height);
    shielded(|| match (info.format, info.animated) {
        (Format::Gif, _) => gif(bytes, w, h),
        (Format::Png, true) => apng(bytes, w, h),
        (Format::Webp, true) => webp(bytes, w, h),
        (format, _) => Ok(Timeline::still(format, w, h)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(delays: &[f64]) -> Timeline {
        Timeline::of_delays(Format::Gif, 4, 4, delays)
    }

    #[test]
    fn delays_are_the_files_within_reason() {
        // Under 20 ms (0 above all): 100 ms. A minute stays a minute (0.3
        // held it to 10 s).
        let t = line(&[0.0, 0.01, 0.02, 0.5, 60.0]);
        let want = [0.0, 0.1, 0.2, 0.22, 0.72];
        for (i, w) in want.iter().enumerate() {
            assert!((t.start(i as u32) - w).abs() < 1e-9, "frame {i}");
        }
        assert!((t.duration - 60.72).abs() < 1e-9);
        assert!((line(&[f64::NAN, 0.1]).duration - 0.2).abs() < 1e-9);
        assert!((t.mean_delay() - 60.72 / 5.0).abs() < 1e-9);
        // No frame is shown for less than a fiftieth of a second.
        for i in 1..5 {
            assert!(
                t.start(i) - t.start(i - 1) >= MIN_SHOWN - 1e-12,
                "frame {i}"
            );
        }
    }

    #[test]
    fn the_frame_due_is_the_last_that_has_started() {
        // Delays a binary fraction can hold, so the starts are exact.
        let t = line(&[0.125, 0.25, 0.375]);
        assert_eq!(t.frames(), 3);
        assert_eq!(t.duration, 0.75);
        for (at, frame) in [
            (0.0, 0),
            (0.124, 0),
            (0.125, 1),
            (0.37, 1),
            (0.375, 2),
            (0.74, 2),
        ] {
            assert_eq!(t.frame_at(at, true), frame, "at {at}");
            assert_eq!(t.frame_at(at, false), frame, "at {at}");
        }
        // Past the end it wraps to the first frame, or holds the last.
        assert_eq!(t.frame_at(0.75, true), 0);
        assert_eq!(t.frame_at(0.75 + 0.25, true), 1);
        assert_eq!(t.frame_at(6.0 + 0.5, true), 2);
        assert_eq!(t.frame_at(0.75, false), 2);
        assert_eq!(t.frame_at(99.0, false), 2);
        // Before the start: wrapped from the end, or held at the first.
        assert_eq!(t.frame_at(-0.1, true), 2);
        assert_eq!(t.frame_at(-0.1, false), 0);
        assert_eq!(t.frame_at(f64::NAN, true), 0);
        assert_eq!(t.after(0), 1);
        assert_eq!(t.after(2), 0);
    }

    #[test]
    fn the_next_frame_is_due_at_its_start_however_soon() {
        let near = |got: Option<f64>, want: f64| got.is_some_and(|g| (g - want).abs() < 1e-12);
        let t = line(&[0.125, 0.25, 0.375]);
        assert_eq!(t.next_due(0.0), Some(0.125));
        assert_eq!(t.next_due(0.25), Some(0.125));
        // The last frame's successor is the first of the next pass.
        assert_eq!(t.next_due(0.5), Some(0.25));
        assert_eq!(t.next_due(0.75 + 0.5), Some(0.25));
        // Close to a boundary: the time left, not a frame's least delay.
        assert!(near(t.next_due(0.124), 0.001));
        // A 50-a-second animation is shown 50 times a second (0.3: 30).
        let fast = line(&[0.02; 10]);
        assert_eq!(fast.next_due(0.0), Some(0.02));
        // A third of the way through a frame of it: two thirds of it left.
        assert!(near(fast.due_after(1, 0.02 + 0.02 / 3.0), 0.02 * 2.0 / 3.0));
        // After a frame of the caller's choosing: a clock that woke a
        // millisecond before frame 1 starts and shows it already waits
        // for frame 2 from where it is.
        assert_eq!(t.due_after(1, 0.124), Some(0.251));
        assert_eq!(t.due_after(0, 0.0), Some(0.125));
        // The same at the loop's end: the first frame of the next pass,
        // then its second.
        assert!(near(t.due_after(0, 0.749), 0.126));
        assert_eq!(t.due_after(2, 0.5), Some(0.25));
        assert!(near(t.due_after(2, 0.749), 0.001));
        // A first frame of most of the pass: shown a hair early at the
        // loop's end, the second is a whole first frame away.
        let long_first = line(&[0.1, 0.02]);
        assert!(near(long_first.due_after(0, 0.119), 0.101));
        assert!(near(long_first.due_after(1, 0.119), 0.001));
        // A still asks for nothing.
        assert_eq!(line(&[0.5]).due_after(0, 0.0), None);
        assert_eq!(line(&[0.5]).next_due(0.0), None);
        assert_eq!(line(&[0.5]).frame_at(3.0, true), 0);
        assert_eq!(line(&[0.5]).duration, 0.0);
    }
}
