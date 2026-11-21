//! Tables a theme makes up and hands to a draw call: what they hold is
//! read only up to what the call takes (a ramp's 16 colours, a gradient's
//! 16 stops), for a native loop over them is not stopped by the deadline
//! (round 2, R2-E-2: a forged ramp of 150 000 colours held a frame for
//! 650 ms against its 8 ms).

use std::time::{Duration, Instant};

use gmnb_theme::layer::{Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

fn load(name: &str, top: &str, body: &str) -> Theme {
    let dir = std::env::temp_dir().join(format!("gmnb-hostile-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        format!(
            "{top}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n{body}\nend }} }} }}"
        ),
    )
    .unwrap();
    let t =
        Theme::load(Source::folder("t", &dir), Limits::default()).unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&dir);
    t
}

/// How long a frame of the theme took, and what it said.
fn frame(theme: &Theme) -> (Duration, String) {
    let t = Instant::now();
    let r = theme.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(400.0, 300.0),
    );
    let took = t.elapsed();
    (
        took,
        match r {
            Ok(d) => format!("drawn {}", d.list.ops.len()),
            Err(e) => format!("{e:?}"),
        },
    )
}

/// `draw:field` was removed in 0.4 (it was handed tables a theme makes up,
/// a ramp's of a hundred thousand colours among them): given such a table
/// it reads none of it, and only says it was removed.
#[test]
fn a_removed_call_given_a_huge_table_reads_none_of_it() {
    let theme = load(
        "ramp",
        r##"
        local one = { r = 0, g = 0, b = 0, a = 1 }
        local many = {}
        for i = 1, 150000 do many[i] = one end
        local forged = { id = 1, colors = many, edge = { 0, 1 }, cycle = false }
        local buf = buffer.create(2 * 2 * 4)
        "##,
        r##"
        draw:field(0, 0, 40, 40, { data = buf, cols = 2, rows = 2, channels = 1, ramp = forged })
        "##,
    );
    let (took, said) = frame(&theme);
    assert!(said.contains("draw:field: removed in GMNB 0.4"), "{said}");
    assert!(took < Duration::from_millis(100), "{took:?}");
}

#[test]
fn a_gradient_with_a_hundred_thousand_stops_is_refused_unread() {
    let theme = load(
        "stops",
        r##"
        local stops = {}
        for i = 1, 150000 do stops[i] = 0.5 end
        local g = { kind = "linear", colors = { { r = 0, g = 0, b = 0, a = 1 }, { r = 1, g = 1, b = 1, a = 1 } }, stops = stops }
        "##,
        r##"
        draw:rect(0, 0, 10, 10, g)
        "##,
    );
    let (took, said) = frame(&theme);
    assert!(said.contains("stops"), "{said}");
    assert!(took < Duration::from_millis(100), "{took:?}");
}

/// No text of `theme` that GMNB shows has a NUL character in it.
fn nul_free(what: &str, text: &str) {
    assert!(!text.contains('\0'), "{what}: {text:?}");
}

/// The third outside review's item 1: a NUL character in any of a theme's
/// texts GMNB shows (its name, description, author, version and licence;
/// an option's label, description and group; a choice's label, or its id
/// when it has none; an action's label and tooltip; its notes, its
/// printed lines and its errors) is shown as U+FFFD. Settings hands these
/// to glib, whose conversion to C text unwraps an interior NUL check in a
/// debug build: a panic. Luau's strings may hold one ("\0").
#[test]
fn a_nul_in_a_luau_themes_texts_is_never_shown() {
    let dir = std::env::temp_dir().join(format!("gmnb-hostile-{}-nul", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        r#"
print("printed\0here")
return {
    api = 1,
    name = "Na\0me",
    description = "Desc\0ription",
    author = "Au\0thor",
    version = "1\0",
    license = "Li\0cence",
    ["un\0known"] = true,
    options = { {
        id = "o",
        type = "choice",
        label = "La\0bel",
        description = "Op\0tion",
        group = "Gr\0oup",
        choices = { { id = "a", label = "Ch\0oice" }, { id = "b\0c" } },
        actions = { { label = "Ac\0tion", tooltip = "Ti\0p", run = function() end } },
    } },
    layers = { background = { draw = function(draw, frame)
        print("drawn\0here")
        draw:image(gmnb.image("no\0such.png"), 0, 0, 1, 1)
        error("dr\0aw")
    end } },
}"#,
    )
    .unwrap();
    let theme =
        Theme::load(Source::folder("t", &dir), Limits::default()).unwrap_or_else(|e| panic!("{e}"));
    let meta = &theme.def.meta;
    for (what, text) in [
        ("name", Some(&meta.name)),
        ("description", meta.description.as_ref()),
        ("author", meta.author.as_ref()),
        ("version", meta.version.as_ref()),
        ("licence", meta.license.as_ref()),
    ] {
        let text = text.expect(what);
        nul_free(what, text);
        assert!(text.contains('\u{FFFD}'), "{what}: {text:?}");
    }
    // (A choice's id is its value, never shown: it stays as the theme gave
    // it, and its label, which GMNB shows in its place, is shown.)
    let shown = format!("{:?}", theme.def.options).replace(r#"id: "b\0c""#, "");
    assert!(!shown.contains("\\0"), "the options: {shown}");
    assert!(
        shown.contains("La\u{FFFD}bel") && shown.contains("b\u{FFFD}c"),
        "{shown}"
    );
    for n in &theme.notes.list {
        nul_free("a load note", &n.to_string());
    }
    let r = theme.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(10.0, 10.0),
    );
    match r {
        Err(Failure::Failed(e)) => nul_free("the draw's error", &e.to_string()),
        other => panic!("{other:?}"),
    }
    for line in theme.take_log() {
        nul_free("a printed line", &line);
    }
    for n in theme.take_draw_notes() {
        nul_free("a draw note", &n.to_string());
    }
    // A theme whose file fails: its error.
    std::fs::write(dir.join("theme.luau"), r#"error("lo\0ad")"#).unwrap();
    let e = Theme::load(Source::folder("t", &dir), Limits::default())
        .err()
        .expect("fails");
    nul_free("the load's error", &e.to_string());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fourth review's item 3: a finite number past what a 32-bit float
/// holds (1e300) is the largest of its sign to Luau's colour calls. It
/// became an infinity, and `gmnb.hsl`, `gmnb.mix` and `gmnb.alpha` gave
/// back colours whose parts weren't numbers (NaN); where a call clamps it
/// gives 0.3's colour still; a number that isn't finite is an error, as it
/// was.
#[test]
fn a_number_past_a_floats_range_is_the_largest_to_the_colour_calls() {
    let printed = |name: &str, body: &str| -> Vec<String> {
        let theme = load(name, "", body);
        let (_, drawn) = frame(&theme);
        assert!(drawn.starts_with("drawn"), "{name}: {drawn}");
        theme.take_log()
    };
    // What was NaN: finite now (a hue; a mix past `b`, its parts the
    // largest float, clamped to 1 where they are drawn; no opacity).
    for (what, call) in [
        ("hsl", "gmnb.hsl(1e300, 0.5, 0.5)"),
        ("mix", "gmnb.mix('#000000', '#ffffff', 1e300)"),
        ("alpha", "gmnb.alpha('#ff000000', 1e300)"),
    ] {
        let lines = printed(
            &format!("huge-{what}"),
            &format!(
                "local c = {call} for _, k in {{ 'r', 'g', 'b', 'a' }} do \
                 local v = c[k] print(k, v == v and v ~= math.huge and v ~= -math.huge) end"
            ),
        );
        assert_eq!(
            lines,
            ["r\ttrue", "g\ttrue", "b\ttrue", "a\ttrue"],
            "{what}"
        );
    }
    // What 0.3 clamped, as it did: an opaque colour's opacity at 1e300 is 1,
    // a contrast target is 21's, a colour's part is 1.
    let lines = printed(
        "huge-as-0-3",
        "print(gmnb.alpha('#ff0000', 1e300).a) \
         local a, b = gmnb.with_contrast('#777777', '#ffffff', 1e300), gmnb.with_contrast('#777777', '#ffffff', 21) \
         print(a.r == b.r and a.g == b.g and a.b == b.b) \
         local c, d = gmnb.hsl(0, 1e300, 0.5), gmnb.hsl(0, 1, 0.5) \
         print(c.r == d.r and c.g == d.g and c.b == d.b)",
    );
    assert_eq!(lines, ["1", "true", "true"]);
    // What isn't finite is an error, as before.
    for (what, call) in [
        ("hsl", "gmnb.hsl(math.huge, 0.5, 0.5)"),
        ("mix", "gmnb.mix('#000000', '#ffffff', 0/0)"),
        ("alpha", "gmnb.alpha('#ff0000', -math.huge)"),
    ] {
        let theme = load(&format!("inf-{what}"), "", &format!("local c = {call}"));
        let (_, drawn) = frame(&theme);
        assert!(
            drawn.contains(&format!("gmnb.{what}: a number that isn't finite")),
            "{what}: {drawn}"
        );
    }
}
