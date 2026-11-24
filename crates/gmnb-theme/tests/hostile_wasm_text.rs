//! Round 0, area H (S0-H-2, Low): the imports that read a name or a colour out
//! of the module's memory (`color_hex`, `note`, `ctx_option_*`) copied however
//! many bytes the module said, up to its whole memory of 64 MiB, and checked
//! them as UTF-8, in one call that no deadline can stop (90 ms for one
//! `color_hex` of 64 MiB on 4e5391a, the module's own fill of it included;
//! bounded by the memory ceiling, once a hook: it is switched off past four
//! times its time). The length is now held to 4,096 bytes before a byte is
//! copied, as a file's path is.
use std::path::PathBuf;

use gmnb_theme::layer::{Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A theme (a Luau file beside) whose module's background runs `body`, its
/// memory of `pages` pages.
fn theme(name: &str, pages: u32, body: &str) -> (Dir, Theme) {
    let wat = format!(
        r#"(module
  (import "gmnb" "color_hex" (func $color_hex (param i32 i32 i32) (result i32)))
  (import "gmnb" "note" (func $note (param i32 i32) (result f64)))
  (import "gmnb" "ctx_option_kind" (func $kind (param i32 i32) (result i32)))
  (import "gmnb" "ctx_option_number" (func $number (param i32 i32) (result f64)))
  (import "gmnb" "ctx_option_text" (func $text (param i32 i32 i32 i32) (result i32)))
  (import "gmnb" "print" (func $print (param i32 i32)))
  (memory (export "memory") {pages})
  (func (export "draw_background") (result f64)
    {body}
    (f64.const nan)))"#
    );
    let dir = std::env::temp_dir().join(format!("gmnb-hostile-text-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
    )
    .unwrap();
    std::fs::write(dir.join("theme.wasm"), wat::parse_str(&wat).unwrap()).unwrap();
    let t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(t.notes.is_empty(), "{name}: {:?}", t.notes);
    (Dir(dir), t)
}

fn draw(t: &Theme) -> Result<(), String> {
    match t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(100.0, 100.0),
    ) {
        Ok(_) => Ok(()),
        Err(Failure::Failed(e)) => Err(e.to_string()),
        Err(other) => Err(format!("{other:?}")),
    }
}

#[test]
fn text_past_4096_bytes_is_read_as_any_other() {
    // (0.3 refused more than 4,096 bytes before a byte was copied; 0.4,
    // round 23, reads a text to its length, within the module's memory: what
    // 8,192 bytes of `a` are, as 4,096 of them are below.)
    let ok = "(memory.fill (i32.const 0) (i32.const 97) (i32.const 16384))
        (if (i32.ne (call $color_hex (i32.const 0) (i32.const 8192) (i32.const 16384)) (i32.const 0)) (then unreachable))
        (if (f64.eq (call $note (i32.const 0) (i32.const 8192)) (call $note (i32.const 0) (i32.const 8192))) (then unreachable))
        (if (i32.ne (call $kind (i32.const 0) (i32.const 8192)) (i32.const 0)) (then unreachable))
        (if (i32.ne (call $text (i32.const 0) (i32.const 8192) (i32.const 16384) (i32.const 8)) (i32.const -1)) (then unreachable))";
    let (_d, t) = theme("long", 1, ok);
    assert_eq!(draw(&t), Ok(()));
    // A length that is negative is a huge one, as everywhere: past the
    // memory, refused before a byte is copied.
    for (call, words) in [
        (
            "(drop (call $color_hex (i32.const 0) (i32.const -1) (i32.const 8192)))",
            "aren't in the module's memory",
        ),
        (
            "(drop (call $note (i32.const 0) (i32.const -1)))",
            "aren't in the module's memory",
        ),
    ] {
        let (_d, t) = theme("past", 1, call);
        for attempt in 0..2 {
            let e = draw(&t).expect_err(call);
            assert!(e.contains(words), "{call} ({attempt}): {e}");
        }
    }
}

#[test]
fn text_of_4096_bytes_or_less_is_read_as_before() {
    let ok = "(memory.fill (i32.const 0) (i32.const 97) (i32.const 4096))
        (if (i32.ne (call $color_hex (i32.const 0) (i32.const 4096) (i32.const 8192)) (i32.const 0)) (then unreachable))
        (if (f64.eq (call $note (i32.const 0) (i32.const 4096)) (call $note (i32.const 0) (i32.const 4096))) (then unreachable))
        (if (i32.ne (call $kind (i32.const 0) (i32.const 4096)) (i32.const 0)) (then unreachable))
        (if (i32.ne (call $text (i32.const 0) (i32.const 4096) (i32.const 8192) (i32.const 8)) (i32.const -1)) (then unreachable))";
    let (_d, t) = theme("ok", 1, ok);
    assert_eq!(draw(&t), Ok(()));
    // A pointer past the memory is still the memory's refusal.
    let (_d, t) = theme(
        "far",
        1,
        "(drop (call $color_hex (i32.const 65530) (i32.const 10) (i32.const 8192)))",
    );
    let e = draw(&t).unwrap_err();
    assert!(e.contains("aren't in the module's memory"), "{e}");
}

/// Gemini's eleventh review: `print`'s bytes are in the module's memory, as
/// every call's are ("N bytes at X aren't in the module's memory"), and the
/// line is then cut at 1,024 bytes. Its length was cut as a signed number
/// first: one past 2^31 (a negative i32) printed an empty line, and one past
/// the memory's end a line of its first 1,024 bytes.
#[test]
fn print_reads_only_what_is_in_the_memory_then_cuts_the_line() {
    for (call, words) in [
        (
            "(call $print (i32.const 0) (i32.const -1))",
            "4294967295 bytes at 0",
        ),
        (
            "(call $print (i32.const 0) (i32.const 65537))",
            "65537 bytes at 0",
        ),
        (
            "(call $print (i32.const 65530) (i32.const 10))",
            "10 bytes at 65530",
        ),
        (
            "(call $print (i32.const -1) (i32.const 2))",
            "2 bytes at 4294967295",
        ),
    ] {
        let (_d, t) = theme("print-past", 1, call);
        let e = draw(&t).expect_err(call);
        assert!(
            e.contains(&format!("{words} aren't in the module's memory")),
            "{call}: {e}"
        );
        assert!(t.take_log().is_empty(), "{call}");
    }
    // Within it: the line, cut at 1,024 bytes; the whole memory too.
    let (_d, t) = theme(
        "print-in",
        1,
        "(memory.fill (i32.const 0) (i32.const 97) (i32.const 65536))
         (call $print (i32.const 0) (i32.const 5))
         (call $print (i32.const 0) (i32.const 65536))
         (call $print (i32.const 65535) (i32.const 1))
         (call $print (i32.const 65536) (i32.const 0))",
    );
    assert_eq!(draw(&t), Ok(()));
    assert_eq!(
        t.take_log(),
        [
            "aaaaa".to_string(),
            "a".repeat(1024),
            "a".into(),
            String::new()
        ]
    );
}

/// Astra's sixteenth review (the WebAssembly host), 16-A3: `print` cuts a
/// line at the last character that ends at or before 1,024 bytes, and the
/// text it keeps is UTF-8 or the call traps, as every call's text. It cut
/// inside a character (1,023 bytes and then `é`: a line of 1,026 bytes,
/// ending in U+FFFD) and put U+FFFD for bytes that aren't UTF-8.
#[test]
fn print_cuts_at_a_character_boundary() {
    // Astra's probe: 1,023 `a`s, then `é` (195, 169), printed as 1,025.
    let (_d, t) = theme(
        "print-cut",
        1,
        "(memory.fill (i32.const 0) (i32.const 97) (i32.const 1023))
         (i32.store8 (i32.const 1023) (i32.const 195))
         (i32.store8 (i32.const 1024) (i32.const 169))
         (call $print (i32.const 0) (i32.const 1025))",
    );
    assert_eq!(draw(&t), Ok(()));
    assert_eq!(t.take_log(), ["a".repeat(1023)]);
    // The same `é` one byte sooner, whole within 1,024: kept.
    let (_d, t) = theme(
        "print-whole",
        1,
        "(memory.fill (i32.const 0) (i32.const 97) (i32.const 1022))
         (i32.store8 (i32.const 1022) (i32.const 195))
         (i32.store8 (i32.const 1023) (i32.const 169))
         (call $print (i32.const 0) (i32.const 2000))",
    );
    assert_eq!(draw(&t), Ok(()));
    assert_eq!(t.take_log(), [format!("{}é", "a".repeat(1022))]);
    // Bytes that aren't UTF-8 in what it keeps, and a text that ends
    // inside a character: the call traps, and prints nothing.
    for (name, body) in [
        (
            "print-bad",
            "(memory.fill (i32.const 0) (i32.const 97) (i32.const 20))
             (i32.store8 (i32.const 10) (i32.const 255))
             (call $print (i32.const 0) (i32.const 20))",
        ),
        (
            "print-ends-inside",
            "(memory.fill (i32.const 0) (i32.const 97) (i32.const 20))
             (i32.store8 (i32.const 19) (i32.const 195))
             (call $print (i32.const 0) (i32.const 20))",
        ),
    ] {
        let (_d, t) = theme(name, 1, body);
        let e = draw(&t).expect_err(name);
        assert!(e.contains("text that isn't UTF-8"), "{name}: {e}");
        assert!(t.take_log().is_empty(), "{name}");
    }
}
