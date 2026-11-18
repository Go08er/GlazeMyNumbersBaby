//! The SDK's wrappers for the rest of what a Luau theme can call, held to
//! Luau's calls: `modules/tour` (built by `modules/build.sh` into
//! `tests/themes/tour/theme.wasm`, a theme that is its module alone) calls
//! each once in its background; its Luau twin below makes the same calls.
//! The same frame, op for op (so each wrapper's arguments, their order, and
//! the tables it writes for a font or a shadow, are what Luau's call is
//! given), the same pictures, sounds, notes and log.
use std::path::{Path, PathBuf};

use gmnb_theme::events::{Event, EventKind, KeyKind, Page};
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

const TWIN: &str = r##"
local function background(draw, frame)
	local red = { r = 1, g = 0.25, b = 0, a = 0.5 }
	local white = gmnb.white
	local function number(x, y, w, h) draw:rect(x, y, w, h, white) end

	draw:rounded_rect(1.5, 2.5, 40, 30, 6, red)
	draw:rounded_rect(10, 0, 80, 20, { 1, 2.5, 3, 40 }, white)
	draw:border(5, 6, 70, 40, { 1, 2, 3, 4 }, 2, red)
	local shadow = { x = 2, y = 3, blur = 8, spread = 1, color = { r = 0, g = 0, b = 0, a = 0.5 }, inset = false }
	draw:shadow(10, 10, 50, 30, 6, shadow)
	draw:push_shadow({ shadow, { x = 0, y = 0, blur = 4.5, spread = 0, color = red, inset = true } })
	draw:rect(0, 0, 20, 20, red)
	draw:pop()
	draw:push_blend("screen")
	draw:rect(0, 0, 9, 9, red)
	draw:pop()
	draw:rect(1, 1, 5, 5, white)
	draw:pop()
	draw:save()
	draw:rotate(30)
	draw:rect(0, 0, 4, 4, white)
	draw:restore()

	local path = gmnb.svg_path("M6 12.5h12 l-3 4 z"):line_to(5, 5):circle(20, 20, 4)
	draw:fill(path, red, "even-odd")
	draw:stroke(path, { width = 2.5, cap = "round", join = "bevel", dash = { 4, 2 }, dash_offset = 1 }, white)
	draw:stroke(path, 1, red)

	local font = { family = { "Inter", "DejaVu Sans" }, size = 20, weight = 700, italic = true, spacing = 0.05, features = { "tnum" }, variations = { opsz = 24 } }
	draw:text("Hello", 3, 4, nil, red)
	draw:text("1 234", 10, 60, font, white)
	number(0, 70, draw:text_size("1 234", font))
	number(1, 70, draw:text_size("Hello"))

	number(0, 80, gmnb.luminance(red), 1)
	number(1, 80, gmnb.worst_contrast(red, { white, gmnb.black, red }), 1)
	local b = gmnb.base(true, red)
	for i, c in { b.bg, b.fg, b.accent, b.accent_text, b.danger, b.series[4] } do
		draw:rect(i - 1, 81, 1, 1, c)
	end
	draw:rect(0, 82, 1, 1, gmnb.base(false).on_accent)
	draw:rect(1, 82, 1, 1, gmnb.transparent)
	number(2, 82, gmnb.TEXT_CONTRAST, gmnb.UI_CONTRAST)

	local base = frame.ctx.base
	draw:rect(0, 84, 1, 1, base.colors.fg)
	draw:rect(1, 84, 1, 1, base.colors.series[6])
	draw:rect(2, 84, 1, 1, base.text_scrim)
	number(3, 84, base.shape.radius, base.shape.row_radius)
	number(4, 84, base.shape.card_radius, 1)
	number(5, 84, base.text.title.size, base.text.strong.weight)
	draw:text(base.text.body.family[1], 0, 86, nil, white)

	local e = gmnb.ease
	for i, v in {
		e.linear(0.3), e.in_quad(0.3), e.out_quad(0.3), e.in_out_quad(0.3), e.in_out_quad(0.7),
		e.in_cubic(0.3), e.out_cubic(0.3), e.in_out_cubic(0.3), e.in_out_cubic(0.7),
		e.out_quart(0.3), e.out_back(0.6),
	} do
		number(i - 1, 88, v, 1)
	end
	number(0, 89, gmnb.api, 1)
	gmnb.warn("the tour was here")

	local image = gmnb.image("still.png")
	draw:image(image, 0, 0, image.width, image.height)
	local anim = gmnb.animation("anim.gif")
	draw:image(anim, 0, 0, 20, 20, { filter = "linear", time = 0.05, loop = false })
	draw:image(anim, 0, 0, 20, 20)
	number(0, 90, anim.frames or -1, anim.duration or -1)
	local missing = gmnb.image("missing.png")
	number(1, 90, if missing.id then missing.width else -1, 1)
	local pixels = gmnb.pixels(2, 2)
	local set = pixels:set(buffer.fromstring("\xff\x00\x00\xff\x00\xff\x00\xff\x00\x00\xff\xff\xff\xff\xff\x80"))
	number(2, 90, if set then 1 else 0, 1)
	number(3, 90, pixels.width, pixels.height)
	draw:image(pixels, 0, 0, 4, 4, { filter = "nearest" })

	local synth = gmnb.synth({ layers = { { wave = "triangle", freq = "A4" } } })
	local file = gmnb.sound("tick.wav", { gain = 0.5 })
	number(0, 92, synth.id, file.id)
	return nil
end
return {
	api = 1,
	name = "Tour",
	style = function(ctx)
		local b = ctx.base
		local c = b.colors
		local lift = gmnb.mix(c.surface, gmnb.white, gmnb.luminance(c.bg))
		return {
			colors = { surface = lift, accent = c.series[3] },
			shape = { radius = b.shape.radius * 2, card_radius = b.shape.card_radius + b.shape.row_radius },
			text = { title = { size = b.text.title.size + 2, weight = b.text.strong.weight } },
		}
	end,
	sound = function(event, ctx)
		local chime = gmnb.synth({ layers = { { wave = "sine", freq = "A5" } } })
		return { sound = chime, volume = 0.5, pan = event.pan }
	end,
	layers = { background = { draw = background } },
}
"##;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A WAV file of a few samples.
fn wav() -> Vec<u8> {
    let samples: Vec<u8> = (0..64i16).flat_map(|x| (x * 300).to_le_bytes()).collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + samples.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(48_000u32.to_le_bytes());
    out.extend(96_000u32.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((samples.len() as u32).to_le_bytes());
    out.extend(&samples);
    out
}

fn folder(tag: &str, theme: (&str, &[u8])) -> (Dir, Theme) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("gmnb-sdk-tour-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(theme.0), theme.1).unwrap();
    let fixtures = manifest.join("../gmnb-media/tests/fixtures");
    for name in ["still.png", "anim.gif"] {
        std::fs::copy(fixtures.join(name), dir.join(name)).unwrap();
    }
    std::fs::write(dir.join("tick.wav"), wav()).unwrap();
    let t = Theme::load_ready(Source::folder("tour", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{tag}: {e}"));
    assert!(t.notes.is_empty(), "{tag}: {:?}", t.notes);
    (Dir(dir), t)
}

#[test]
fn each_of_the_sdks_wrappers_is_luaus_call() {
    let module =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/themes/tour/theme.wasm"))
            .unwrap();
    let (a, tour) = folder("module", ("theme.wasm", &module));
    let (b, luau) = folder("luau", ("theme.luau", TWIN.as_bytes()));
    assert!(tour.is_wasm_only());
    let frame = Frame::sized(200.0, 100.0);
    for ctx in [
        Ctx::default(),
        Ctx {
            dark: true,
            accent: Some([0.3, 0.5, 0.9]),
            opacity: 0.5,
            ..Ctx::default()
        },
    ] {
        let x = tour
            .draw(LayerKind::Background, &ctx, &frame)
            .unwrap_or_else(|e| panic!("module: {e:?}"));
        let y = luau
            .draw(LayerKind::Background, &ctx, &frame)
            .unwrap_or_else(|e| panic!("Luau: {e:?}"));
        assert_eq!(x, y, "{ctx:?}");
        assert!(x.list.ops.len() > 60, "{}", x.list.ops.len());
        let notes = |t: &Theme| -> Vec<String> {
            t.take_draw_notes().into_iter().map(|n| n.message).collect()
        };
        assert_eq!(notes(&tour), notes(&luau));
    }
    let (p, q) = (tour.api().pictures(), luau.api().pictures());
    assert_eq!(p.len(), 3);
    for id in 0..p.len() as u32 {
        let id = gmnb_theme::picture::ImageId(id);
        assert_eq!(p.get(id), q.get(id));
    }
    drop((p, q));
    for id in 0..3 {
        let id = gmnb_theme::picture::ImageId(id);
        assert_eq!(tour.api().canvas(id), luau.api().canvas(id));
    }
    let sounds = |t: &Theme, d: &Dir| {
        let real = std::fs::canonicalize(&d.0).unwrap();
        format!("{:?}", t.sounds().sounds).replace(&*real.to_string_lossy(), "<dir>")
    };
    assert_eq!(sounds(&tour, &a), sounds(&luau, &b));
    assert_eq!(tour.sounds().sounds.len(), 2);
    assert_eq!(tour.take_log(), luau.take_log());
    // Where themes use them: `ctx.base` in `style`, a sound made in `sound`.
    for ctx in [
        Ctx::default(),
        Ctx {
            dark: true,
            accent: Some([0.8, 0.2, 0.3]),
            opacity: 0.4,
            ..Ctx::default()
        },
    ] {
        assert_eq!(
            tour.style_value(&ctx).unwrap(),
            luau.style_value(&ctx).unwrap(),
            "{ctx:?}"
        );
        for pan in [-0.75f32, 0.0, 0.5] {
            let mut press = Event::at(EventKind::Press, Page::Calculator, [10.0, 20.0, 30.0, 40.0]);
            press.key = Some((Some(5), KeyKind::Number));
            let (x, y) = (
                tour.sound_value(&press, pan, &ctx).unwrap().unwrap(),
                luau.sound_value(&press, pan, &ctx).unwrap().unwrap(),
            );
            assert_eq!(x, y, "{ctx:?} {pan}");
        }
    }
    assert_eq!(sounds(&tour, &a), sounds(&luau, &b));
    assert_eq!(tour.sounds().sounds.len(), 3);
}
