//! Sound files (docs/theming-media.md, "Sound files"): WAV through
//! `hound`, Ogg Vorbis through `lewton`, both safe Rust. What a file is, is
//! read from its first bytes, never from its name. Its channels (one or
//! two) and its rate (above 0) are read from its header before a sample
//! is decoded.

use std::io::Cursor;

use crate::recipe::{RATE, limits};
use crate::resample::{resample, resampled_len};

/// What a file's first bytes say it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wav,
    OggVorbis,
}

/// `RIFF….WAVE` is WAV, `OggS` is Ogg; anything else is refused.
pub fn sniff(bytes: &[u8]) -> Option<Kind> {
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        Some(Kind::Wav)
    } else if bytes.len() >= 4 && &bytes[..4] == b"OggS" {
        Some(Kind::OggVorbis)
    } else {
        None
    }
}

/// A decoded file: samples from -1 to 1, one list per channel.
struct Decoded {
    rate: u32,
    channels: Vec<Vec<f64>>,
}

fn check_format(channels: u32, rate: u32) -> Result<(), String> {
    if channels == 0 || channels > u32::from(limits::FILE_CHANNELS) {
        return Err(format!("{channels} channels (a sound has 1 or 2)"));
    }
    // (A rate of 0 says nothing of how long a sample is: the resampler
    // divides by it.)
    if rate == 0 {
        return Err("0 samples a second (a sound has a rate above 0)".into());
    }
    Ok(())
}

fn wav(bytes: &[u8]) -> Result<Decoded, String> {
    let mut reader = hound::WavReader::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    check_format(u32::from(spec.channels), spec.sample_rate)?;
    let float = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Int, 8 | 16 | 24 | 32) => false,
        (hound::SampleFormat::Float, 32) => true,
        (format, bits) => {
            return Err(format!(
                "{bits}-bit {format:?} samples (a WAV sound is 8, 16, 24 or 32-bit, or 32-bit float)"
            ));
        }
    };
    // The header says how much is to come. (Room is made for no more than
    // the file's bytes can hold: a header cut from a longer file, or one
    // that says "as long as it goes", asks for more than is there.)
    let frames = reader.duration() as usize;
    let count = spec.channels as usize;
    let mut channels = vec![Vec::with_capacity(frames.min(bytes.len())); count];
    if float {
        for (i, s) in reader.samples::<f32>().enumerate() {
            let s = s.map_err(|e| e.to_string())?;
            let s = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            channels[i % count].push(f64::from(s));
        }
    } else {
        let full = f64::from(1u32 << (spec.bits_per_sample - 1));
        for (i, s) in reader.samples::<i32>().enumerate() {
            let s = s.map_err(|e| e.to_string())?;
            channels[i % count].push(f64::from(s) / full);
        }
    }
    if channels.iter().any(|c| c.len() != frames) {
        return Err("the file ends before its samples do".into());
    }
    Ok(Decoded {
        rate: spec.sample_rate,
        channels,
    })
}

/// An Ogg Vorbis file: one logical stream, or several one after another
/// (a chained file, as `cat a.ogg b.ogg` makes), all of them kept, each
/// ending where its own pages say. The streams are read here, packet by
/// packet, as lewton's `OggStreamReader` reads the first of them; its own
/// handling of a chained file starts a stream's count of samples at the end
/// of its first page, which cuts away the last packet of a stream that is
/// one page long (a short sound).
fn ogg(bytes: &[u8]) -> Result<Decoded, String> {
    use lewton::audio::{PreviousWindowRight, read_audio_packet_generic};
    use lewton::header::{read_header_comment, read_header_ident, read_header_setup};
    use lewton::samples::{InterleavedSamples, Samples};
    // (Every error as lewton's reader says it.)
    fn describe(e: impl Into<lewton::VorbisError>) -> String {
        e.into().to_string()
    }
    // (The Ogg reader's own, in lewton's words for them: lewton is built
    // without its Ogg reader, whose ogg is 0.8.)
    fn describe_ogg(_: ogg::OggReadError) -> String {
        "Ogg decode problem".into()
    }
    let mut packets = ogg::PacketReader::new(Cursor::new(bytes));
    // The first stream's three headers, as lewton's
    // `inside_ogg::read_headers` reads them: the identification header,
    // then the comment and setup headers, skipping other streams' packets.
    let first = packets.read_packet_expected().map_err(describe_ogg)?;
    let mut ident = read_header_ident(&first.data).map_err(describe)?;
    let mut serial = first.stream_serial();
    let next_of_stream = |packets: &mut ogg::PacketReader<Cursor<&[u8]>>| loop {
        let packet = packets.read_packet_expected().map_err(describe_ogg)?;
        if packet.stream_serial() == serial {
            return Ok::<_, String>(packet);
        }
    };
    let comment = next_of_stream(&mut packets)?;
    read_header_comment(&comment.data).map_err(describe)?;
    let setup_packet = next_of_stream(&mut packets)?;
    let mut setup = read_header_setup(
        &setup_packet.data,
        ident.audio_channels,
        (ident.blocksize_0, ident.blocksize_1),
    )
    .map_err(describe)?;
    packets.delete_unread_packets();
    let count = u32::from(ident.audio_channels);
    let rate = ident.audio_sample_rate;
    check_format(count, rate)?;
    let count = count as usize;
    let mut channels: Vec<Vec<f64>> = vec![Vec::new(); count];
    // The stream being read: the decoder's window, where its samples start,
    // and its position (in samples, from its start) once a page has ended.
    let mut window = PreviousWindowRight::new();
    let mut start = 0;
    let mut position: Option<u64> = None;
    while let Some(packet) = packets.read_packet().map_err(describe_ogg)? {
        if packet.stream_serial() != serial {
            // (Another stream's packet that doesn't start one: not this
            // file's sound, as in lewton.)
            if !packet.first_in_stream() {
                continue;
            }
            // The next stream of a chained file, of the same shape.
            end_stream(&mut channels, start, position);
            ident = read_header_ident(&packet.data).map_err(describe)?;
            if usize::from(ident.audio_channels) != count || ident.audio_sample_rate != rate {
                return Err("the file changes its format part way".into());
            }
            let comment = packets.read_packet_expected().map_err(describe_ogg)?;
            read_header_comment(&comment.data).map_err(describe)?;
            let setup_packet = packets.read_packet_expected().map_err(describe_ogg)?;
            let blocks = (ident.blocksize_0, ident.blocksize_1);
            setup = read_header_setup(&setup_packet.data, ident.audio_channels, blocks)
                .map_err(describe)?;
            serial = packet.stream_serial();
            window = PreviousWindowRight::new();
            start = channels[0].len();
            position = None;
            continue;
        }
        let mut decoded: InterleavedSamples<i16> =
            read_audio_packet_generic(&ident, &setup, &packet.data, &mut window)
                .map_err(describe)?;
        // As lewton's reader: the stream's last packet ends at its page's
        // position, once the position is known.
        if let (Some(at), true) = (position, packet.last_in_stream()) {
            decoded.truncate(
                usize::try_from(packet.absgp_page().saturating_sub(at)).unwrap_or(usize::MAX),
            );
        }
        if packet.last_in_page() {
            position = Some(packet.absgp_page());
        } else if let Some(at) = &mut position {
            // (As lewton's count does, in a release build.)
            *at = at.wrapping_add(decoded.num_samples() as u64);
        }
        for (i, s) in decoded.samples.iter().enumerate() {
            channels[i % count].push(f64::from(*s) / 32768.0);
        }
    }
    end_stream(&mut channels, start, position);
    Ok(Decoded { rate, channels })
}

/// The stream whose samples start at `start` is over. Vorbis ends in a
/// whole block; where the sound itself ends is its last page's position
/// (counted from its own start: each stream of a chained file counts
/// afresh).
fn end_stream(channels: &mut [Vec<f64>], start: usize, position: Option<u64>) {
    if let Some(end) = position {
        let end = start.saturating_add(usize::try_from(end).unwrap_or(usize::MAX));
        for c in channels {
            c.truncate(end);
        }
    }
}

/// Decodes a WAV or Ogg Vorbis file to interleaved stereo 16-bit samples
/// at 48 kHz.
///
/// Refused, with the reason: a file of another kind than its first bytes
/// promise, with more than 2 channels or a rate of 0; and one the decoder
/// cannot read. Mono is copied to both channels; another rate is
/// resampled. With `gain` the
/// result is scaled so that its loudest sample is that (0 to 1); without,
/// it plays as recorded.
///
/// A decoder that panics is caught and the file refused.
pub fn decode(bytes: &[u8], gain: Option<f64>) -> Result<Vec<i16>, String> {
    let kind = sniff(bytes).ok_or("neither a WAV nor an Ogg Vorbis file")?;
    let decoded = std::panic::catch_unwind(|| match kind {
        Kind::Wav => wav(bytes),
        Kind::OggVorbis => ogg(bytes),
    })
    .map_err(|_| "the decoder failed on this file".to_string())??;

    let mut channels: Vec<Vec<f64>> = decoded
        .channels
        .iter()
        .map(|c| resample(c, decoded.rate, RATE))
        .collect();
    let frames = resampled_len(decoded.channels[0].len(), decoded.rate, RATE);
    for c in &mut channels {
        c.truncate(frames);
    }
    let (left, right) = (&channels[0], channels.get(1).unwrap_or(&channels[0]));
    let scale = match gain {
        Some(gain) => {
            let peak = left
                .iter()
                .chain(right.iter())
                .fold(0.0f64, |m, v| m.max(v.abs()));
            if peak > 0.0 && gain.is_finite() {
                gain.clamp(0.0, 1.0) * 32767.0 / peak
            } else {
                0.0
            }
        }
        None => 32768.0,
    };
    let mut out = Vec::with_capacity(frames * 2);
    for (l, r) in left.iter().zip(right) {
        out.push((l * scale).round() as i16);
        out.push((r * scale).round() as i16);
    }
    Ok(out)
}
