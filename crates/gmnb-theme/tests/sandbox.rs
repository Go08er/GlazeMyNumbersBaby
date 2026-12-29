//! The theme sandbox's regression tests, part of the theme smoke and
//! contract suite (docs/directions.md §12.13; the owner restored them first
//! in §12.12, when §12.4 still kept every other theme test out):
//!
//! - (a) a theme's Luau has no `require` and no `loadstring`;
//! - (b) precompiled Luau bytecode is refused;
//! - (c) a file outside the theme's folder is refused, also through a link
//!   that leads out of it.
//!
//! Why: the 0.4 cleanup deleted them along with the tests of made-up themes
//! (3b3cff7), but what they hold is the sandbox the theme API promises
//! (§12.6), not a limit on what a theme asks for. Here CI runs them, in
//! `cargo test --workspace`. They are the old tests of these three things,
//! without the caps, limits and deadlines the old files held too.
//!
//! The rest of the suite is `smoke.rs` and `contract.rs` beside this file,
//! and the app's `tests/theme_contract.rs`; the thorough checks of each
//! shipped theme are kept outside the repository (AGENTS.md says where). The
//! modules are made byte by byte, so that no dependency comes back for them.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use gmnb_sound::{FileData, SoundSource, prepare_all};
use gmnb_theme::encoded::{NUMBER, STRING, TABLE};
use gmnb_theme::layer::{Drawn, Frame, LayerKind};
use gmnb_theme::mlua;
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Engine, FunctionHandle, Given, Op, ThemeError, ThemeValue};

// ---- A theme's folder, and what lies outside it ----------------------------

/// A folder of this test's own: `theme` in it is a theme's folder, and what
/// is beside that is outside the theme's.
struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Root {
    fn new(name: &str) -> Root {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("gmnb-sandbox-{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("theme")).unwrap();
        Root(dir)
    }

    /// The theme's folder.
    fn theme(&self) -> PathBuf {
        self.0.join("theme")
    }

    /// Writes `file`, named from the root (`theme/…` is the theme's own).
    fn put(&self, file: &str, bytes: impl AsRef<[u8]>) -> &Root {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
        self
    }

    /// Makes `link`, in the theme's folder, a link to `to`, named from the
    /// root.
    fn link(&self, to: &str, link: &str) -> &Root {
        let path = self.theme().join(link);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(self.0.join(to), path).unwrap();
        self
    }

    /// The theme in Luau of `source`, its modules compiled.
    fn load(&self, source: &str) -> Theme {
        self.put("theme/theme.luau", source);
        self.ready()
    }

    /// The theme the folder holds, its modules compiled.
    fn ready(&self) -> Theme {
        Theme::load_ready(Source::folder("t", &self.theme())).unwrap_or_else(|e| panic!("{e}"))
    }
}

/// A real picture: one that would load, were it the theme's own.
fn fixture(name: &str) -> Vec<u8> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../gmnb-media/tests/fixtures");
    std::fs::read(fixtures.join(name)).unwrap()
}

fn draw(theme: &Theme) -> Drawn {
    let frame = Frame::sized(200.0, 100.0);
    theme
        .draw(LayerKind::Background, &Ctx::default(), &frame)
        .unwrap_or_else(|e| panic!("{e:?}"))
}

fn draw_notes(theme: &Theme) -> Vec<String> {
    let notes = theme.take_draw_notes();
    notes.into_iter().map(|n| n.message).collect()
}

// ---- (a) No `require`, no `loadstring` -----------------------------------------

fn engine() -> Engine {
    Engine::new().unwrap()
}

fn load(e: &Engine, src: &str) -> Result<ThemeValue, ThemeError> {
    e.load("=test", src)
}

/// The function a chunk returns.
fn hook(e: &Engine, src: &str) -> FunctionHandle {
    let given = load(e, src).unwrap();
    match given.as_function() {
        Some(f) => f.clone(),
        None => panic!("not a function: {given:?}"),
    }
}

fn assert_usable(e: &Engine) {
    assert_eq!(load(e, "return 1 + 1").unwrap().given(), Given::Int(2));
    let f = hook(
        e,
        "return function(n) local t = table.create(1000, n) return #t end",
    );
    assert_eq!(e.call(&f, 7).unwrap().given(), Given::Int(1000));
}

/// (From engine.rs.)
#[test]
fn require_and_loadstring_are_gone() {
    let e = engine();
    for name in [
        "require",
        "loadstring",
        "debug",
        "io",
        "getfenv",
        "setfenv",
        "newproxy",
        "load",
        "dofile",
    ] {
        assert_eq!(
            load(&e, &format!("return type({name})")).unwrap().as_str(),
            Some("nil"),
            "{name}"
        );
    }
    assert!(matches!(
        load(&e, "return require('./evil')"),
        Err(ThemeError::Runtime { .. })
    ));
    assert!(matches!(
        load(&e, "return loadstring('return 1')()"),
        Err(ThemeError::Runtime { .. })
    ));
}

// ---- (b) Bytecode is refused ---------------------------------------------------

/// (From engine.rs.)
#[test]
fn bytecode_is_refused() {
    let e = engine();
    let bytecode = mlua::chunk::Compiler::new()
        .compile("return 'from bytecode'")
        .unwrap();
    // Luau's bytecode version, then its type-info version.
    assert_eq!(bytecode[..2], [14, 3]);
    assert_eq!(
        e.load("=bc", &bytecode),
        Err(ThemeError::Unsupported(
            "precompiled Luau bytecode; themes are loaded from source".into()
        ))
    );
    // A compile error's "bytecode" (a 0 then the message), and junk.
    for junk in [b"\0oops".as_slice(), &[3, 1, 2, 3], &[6]] {
        assert!(
            matches!(
                e.load("=bc", junk),
                Err(ThemeError::Unsupported(_) | ThemeError::Syntax(_))
            ),
            "{junk:?}"
        );
    }
    assert_usable(&e);
}

/// A folder whose `theme.luau` is bytecode is no theme. (From style.rs, which
/// gave it a few bytes of another Lua's; here a whole theme's too.)
#[test]
fn a_theme_file_of_bytecode_does_not_load() {
    let root = Root::new("bytecode");
    let source = || Source::folder("t", &root.theme());
    root.put("theme/theme.luau", "\u{1b}Lua");
    assert!(Theme::load(source()).is_err());
    let compiled = mlua::chunk::Compiler::new()
        .compile("return { api = 1, name = 'Bytecode' }")
        .unwrap();
    root.put("theme/theme.luau", compiled);
    match Theme::load(source()) {
        Ok(_) => panic!("bytecode loaded"),
        Err(e) => assert!(e.to_string().contains("precompiled Luau bytecode"), "{e}"),
    }
}

// ---- (c) Files outside the theme's folder are refused --------------------------

/// Files a theme names stay inside its folder. (From style.rs.)
#[test]
fn theme_files_stay_inside_the_folder() {
    let root = Root::new("files");
    root.put("secret.txt", "secret")
        .put("theme/fonts/a.ttf", "font")
        .put("theme/notes.txt", "thanks")
        .link("secret.txt", "fonts/link.ttf")
        .link("theme/fonts/a.ttf", "fonts/inside.ttf");
    let theme = root.load(
        "return { api = 1, name = 'Files',
           fonts = { 'fonts/a.ttf', '../secret.txt', '/etc/passwd', 'fonts/link.ttf',
                     'fonts/inside.ttf', 'fonts/missing.ttf', 'fonts/../../secret.txt', 7 },
           credits = { { title = 'Thanks', file = 'notes.txt' },
                       { title = 'No', file = '../secret.txt' },
                       { title = 'Gone', file = 'gone.txt' } } }",
    );
    assert_eq!(theme.def.fonts, ["fonts/a.ttf", "fonts/inside.ttf"]);
    assert_eq!(theme.font_files().len(), 2);
    assert_eq!(
        theme.credits(),
        [("Thanks".to_string(), "thanks".to_string())]
    );
    let noted: Vec<&str> = theme.notes.list.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(
        noted,
        [
            "fonts[2]",
            "fonts[3]",
            "fonts[7]",
            "fonts[8]",
            "credits[2].",
            "fonts/link.ttf",
            "fonts/missing.ttf",
            "gone.txt"
        ],
        "{:#?}",
        theme.notes.list
    );
    for bad in [
        "", ".", "..", "a/../b", "/a", "a//b", "a\\b", "a/./b", "a\nb",
    ] {
        assert!(!theme::safe_relative(bad), "{bad:?}");
    }
    assert!(theme::safe_relative("fonts/My Font.ttf"));
    for (id, ok) in [
        ("aurora", true),
        ("my-theme_2", true),
        ("2cool", true),
        ("", false),
        ("Aurora", false),
        ("-x", false),
        ("a b", false),
        ("base", false),
    ] {
        assert_eq!(theme::valid_id(id), ok, "{id:?}");
    }
}

/// A theme folder whose files are links out of it, pipes, folders, and
/// names with `..`: it loads, reads none of them, and an ordinary file
/// beside them is read. (From hostile_surface.rs.)
#[test]
fn a_folders_files_that_are_not_its_own_are_not_read() {
    let root = Root::new("not-its-own");
    let dir = root.theme();
    std::fs::create_dir_all(dir.join("dir.txt")).unwrap();
    std::fs::write(dir.join("ok.txt"), "licence").unwrap();
    symlink("/etc/passwd", dir.join("link.txt")).unwrap();
    symlink("/dev/zero", dir.join("zero.png")).unwrap();
    symlink("..", dir.join("up")).unwrap();
    let fifo = std::process::Command::new("mkfifo")
        .arg(dir.join("fifo.txt"))
        .status();
    assert!(fifo.is_ok_and(|s| s.success()));
    // (What `../x` and `up/…` name is there, outside: each is refused for
    // where it is, not for being missing.)
    root.put("x", "outside")
        .put("outside.txt", "outside")
        .put("outside.png", fixture("anim.gif"));
    let theme = root.load(
        r##"
        local ok, e = pcall(gmnb.image, "zero.png")
        local ok2, e2 = pcall(gmnb.image, "fifo.txt")
        local ok3, e3 = pcall(gmnb.animation, "up/outside.png")
        return { api = 1, name = 'T',
          fonts = { "link.txt", "fifo.txt", "dir.txt", "../x", "up/outside.txt", "ok.txt" },
          credits = { { title = "link", file = "link.txt" }, { title = "fifo", file = "fifo.txt" },
                      { title = "dir", file = "dir.txt" }, { title = "up", file = "up/outside.txt" },
                      { title = "dots", file = "../x" }, { title = "ok", file = "ok.txt" } } }
        "##,
    );
    let credits = theme.credits();
    assert_eq!(credits, vec![("ok".to_string(), "licence".to_string())]);
    assert_eq!(theme.font_files().len(), 1);
    assert_eq!(theme.api().pictures().len(), 0);
}

/// `gmnb.image` of a file outside the folder is an empty picture, and noted.
/// (From draw.rs; the files outside are real pictures here, links lead to
/// them too, and `gmnb.animation` is asked for them as well.)
#[test]
fn pictures_outside_the_folder_are_not_loaded() {
    for (call, real) in [("image", "still.png"), ("animation", "anim.gif")] {
        let root = Root::new(call);
        root.put("outside.png", fixture(real))
            .put("theme/images/own.png", fixture(real))
            .link("outside.png", "images/link.png")
            .link(".", "images/up");
        let absolute = root.0.join("outside.png");
        let absolute = absolute.to_str().unwrap();
        let theme = root.load(&format!(
            r##"
            local own = gmnb.{call}("images/own.png")
            assert(own.width > 0 and own.height > 0)
            for _, file in {{ "../outside.png", "/etc/passwd", "{absolute}",
                "images/../../outside.png", "images/link.png", "images/up/outside.png" }} do
                local p = gmnb.{call}(file)
                assert(p.width == 0 and p.height == 0, file)
            end
            return {{ api = 1, name = "T" }}
            "##
        ));
        assert_eq!(theme.api().pictures().len(), 1);
        let path = "is not a path inside the theme's folder";
        assert_eq!(
            draw_notes(&theme),
            [
                format!("gmnb.{call}: \"../outside.png\" {path}"),
                format!("gmnb.{call}: \"/etc/passwd\" {path}"),
                format!("gmnb.{call}: {absolute:?} {path}"),
                format!("gmnb.{call}: \"images/../../outside.png\" {path}"),
                format!("gmnb.{call}: images/link.png leads outside the theme's folder"),
                format!("gmnb.{call}: images/up/outside.png leads outside the theme's folder"),
            ]
        );
    }
}

/// `gmnb.sound` of a file outside the folder plays nothing. (From sound.rs;
/// an absolute path to a real sound is asked for too.)
#[test]
fn sounds_outside_the_folder_are_not_played() {
    let root = Root::new("sounds");
    let tap = gmnb_sound::wav::encode(&[8000, 8000, -8000, -8000]).unwrap();
    root.put("outside.wav", &tap)
        .put("theme/sounds/tap.wav", &tap)
        .link("outside.wav", "sounds/link.wav");
    let absolute = root.0.join("outside.wav");
    let absolute = absolute.to_str().unwrap();
    let theme = root.load(&format!(
        r#"
        local own = gmnb.sound("sounds/tap.wav")
        local out = gmnb.sound("../outside.wav")
        local abs = gmnb.sound("/etc/passwd")
        local far = gmnb.sound("{absolute}")
        local link = gmnb.sound("sounds/link.wav")
        assert(own.id == 1 and out.id == 2 and abs.id == 3 and far.id == 4 and link.id == 5)
        return {{ api = 1, name = "Files", sounds = {{ key = own, error = out }} }}
        "#
    ));
    let notes = theme.take_sound_notes();
    let said: Vec<String> = notes.iter().map(|n| n.to_string()).collect();
    for part in ["sound[2]", "sound[3]", "sound[4]"] {
        let part = format!("{part}: expected a file inside the theme's folder");
        assert!(
            said.iter().any(|n| n.contains(&part)),
            "no {part:?} in {said:#?}"
        );
    }
    let sounds = theme.sounds().sounds;
    assert_eq!(sounds.len(), 5);
    let data = |i: usize| match &sounds[i] {
        SoundSource::File { data, .. } => data.clone(),
        other => panic!("{other:?}"),
    };
    assert!(matches!(data(0), FileData::Path(p) if p.ends_with("sounds/tap.wav")));
    // Paths that lead outside the folder name nothing.
    assert_eq!(sounds[1], SoundSource::Silent);
    assert_eq!(sounds[2], SoundSource::Silent);
    assert_eq!(sounds[3], SoundSource::Silent);
    assert!(matches!(data(4), FileData::Missing(why) if why.contains("outside")));
    // The engine's side: the theme's own plays, the link out of it doesn't.
    let made = prepare_all(&sounds);
    assert!(made[0].as_ref().is_ok_and(|s| !s.is_empty()));
    assert!(made[4].is_err());
}

/// `gmnb.module` of a file outside the folder is no module: its calls do
/// nothing. (From modules.rs; the module outside is a real one here, and a
/// link leads to it too.)
#[test]
fn modules_outside_the_folder_are_left_out() {
    let root = Root::new("modules");
    root.put("paint.wasm", bump_module())
        .put("theme/own.wasm", bump_module())
        .link("paint.wasm", "link.wasm");
    let theme = root.load(
        r#"
        local own = gmnb.module("own.wasm")
        local bad = { gmnb.module("../paint.wasm"), gmnb.module("/abs.wasm"), gmnb.module("link.wasm") }
        return { api = 1, name = "T", layers = { background = { draw = function()
            assert(own:call("bump") == 1)
            for _, m in bad do assert(select('#', m:call("bump")) == 0) end
        end } } }
        "#,
    );
    draw(&theme);
    let mut said: Vec<String> = theme.notes.list.iter().map(|n| n.to_string()).collect();
    said.extend(draw_notes(&theme));
    for part in [
        "\"../paint.wasm\" is not a .wasm file's path inside the theme's folder",
        "\"/abs.wasm\" is not a .wasm file's path inside the theme's folder",
        "link.wasm leads outside the theme's folder",
        "this module was left out",
    ] {
        assert!(
            said.iter().any(|n| n.contains(part)),
            "no {part:?} in {said:#?}"
        );
    }
}

/// `image_load` and `animation_load`, which a theme's own module calls, of
/// files outside the folder: no picture (0), and Luau's notes. (From
/// hostile_wasm.rs, its files outside the folder; they are real pictures
/// here, and the theme is its module alone, as one is now.)
#[test]
fn a_modules_pictures_outside_the_folder_are_luaus_refusals() {
    let outside = ["../outside.png", "/etc/passwd", "images/link.png"];
    for (kind, import, real) in [
        ("image", "image_load", "still.png"),
        ("animation", "animation_load", "anim.gif"),
    ] {
        let root = |name: &str| {
            let root = Root::new(&format!("{name}-{kind}"));
            root.put("outside.png", fixture(real))
                .put("theme/images/own.png", fixture(real))
                .link("outside.png", "images/link.png");
            root
        };
        // What each call gives is how wide its rectangle is.
        let loads = |files: &[&str]| {
            let root = root("wasm");
            root.put("theme/theme.wasm", loading_module(import, files));
            let theme = root.ready();
            assert!(theme.notes.is_empty(), "{kind}: {:?}", theme.notes);
            let widths: Vec<f32> = draw(&theme)
                .list
                .ops
                .iter()
                .map(|op| match op {
                    Op::Rect { rect, .. } => rect[2],
                    other => panic!("{kind}: {other:?}"),
                })
                .collect();
            let pictures = theme.api().pictures().len();
            (widths, pictures, draw_notes(&theme))
        };
        // The theme's own file is a picture (the first, 1) ...
        assert_eq!(loads(&["images/own.png"]), (vec![1.0], 1, vec![]), "{kind}");
        // ... and each outside is refused: no picture (0).
        let (widths, pictures, notes) = loads(&outside);
        assert_eq!((widths, pictures), (vec![0.0; 3], 0), "{kind}");
        // And with Luau's notes, as Luau's own call of the same files.
        let calls: String = outside
            .iter()
            .map(|f| format!("gmnb.{kind}('{f}') "))
            .collect();
        let beside = root("luau");
        let luau = beside.load(&format!(
            "return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw) {calls} end }} }} }}"
        ));
        draw(&luau);
        assert_eq!(notes, draw_notes(&luau), "{kind}");
        assert_eq!(
            notes,
            [
                format!("gmnb.{kind}: \"../outside.png\" is not a path inside the theme's folder"),
                format!("gmnb.{kind}: \"/etc/passwd\" is not a path inside the theme's folder"),
                format!("gmnb.{kind}: images/link.png leads outside the theme's folder"),
            ]
        );
    }
}

// ---- The modules, byte by byte -------------------------------------------------

const I32: u8 = 0x7f;
const F64: u8 = 0x7c;
const END: u8 = 0x0b;

/// `n`, as a module writes an unsigned number.
fn leb(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// `bytes`, after how many they are.
fn counted(bytes: &[u8]) -> Vec<u8> {
    [&leb(bytes.len()), bytes].concat()
}

/// `items`, after how many they are.
fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    [leb(items.len()), items.concat()].concat()
}

fn module(sections: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    for (id, body) in sections {
        out.push(*id);
        out.extend(counted(body));
    }
    out
}

/// A module whose `bump` gives 1.
fn bump_module() -> Vec<u8> {
    module(&[
        (1, vector(&[vec![0x60, 0, 1, I32]])),
        (3, vector(&[vec![0]])),
        (7, vector(&[[counted(b"bump"), vec![0, 0]].concat()])),
        (10, vector(&[counted(&[0, 0x41, 1, END])])),
    ])
}

/// A theme that is its module alone: its background calls `import` (a
/// picture's load) with each of `files`, and draws a rectangle as wide as
/// what the call gives.
fn loading_module(import: &str, files: &[&str]) -> Vec<u8> {
    let number = |x: f64| [&[0x44][..], &x.to_le_bytes()].concat();
    // (A signed number: one byte of it, under 64.)
    let small = |n: usize| {
        assert!(n < 64, "{n}");
        vec![0x41, n as u8]
    };
    let (paint_color, rect, load) = ([0x10, 0], [0x10, 1], [0x10, 2]);
    let (paint_set, paint_get, to_f64) = ([0x21, 0], [0x20, 0], [0xb7]);
    let mut names = Vec::new();
    // One local, the paint.
    let mut code = vec![1, 1, I32];
    code.extend(number(1.0).repeat(4));
    code.extend([paint_color, paint_set].concat());
    for file in files {
        code.extend(number(0.0).repeat(2));
        code.extend([small(names.len()), small(file.len())].concat());
        code.extend(load);
        code.extend(to_f64);
        code.extend(number(1.0));
        code.extend([paint_get, rect].concat());
        names.extend(file.bytes());
    }
    code.extend(number(f64::NAN));
    code.push(END);
    // The theme table, encoded: { api = 1, name = "T" }.
    let text = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
    let table = [
        &[TABLE, 2, 0, 0, 0][..],
        &text("api"),
        &[NUMBER],
        &1f64.to_le_bytes(),
        &text("name"),
        &[STRING],
        &text("T"),
    ]
    .concat();
    let frame = [&(table.len() as u32).to_le_bytes()[..], &table].concat();
    let imported = |name: &str, ty: u8| {
        let names = [counted(b"gmnb"), counted(name.as_bytes())].concat();
        [names, vec![0, ty]].concat()
    };
    module(&[
        (
            1,
            vector(&[
                vec![0x60, 4, F64, F64, F64, F64, 1, I32],
                vec![0x60, 5, F64, F64, F64, F64, I32, 0],
                vec![0x60, 2, I32, I32, 1, I32],
                vec![0x60, 0, 1, F64],
            ]),
        ),
        (
            2,
            vector(&[
                imported("paint_color", 0),
                imported("rect", 1),
                imported(import, 2),
            ]),
        ),
        (3, vector(&[vec![3]])),
        // A memory of one page.
        (5, vector(&[vec![0, 1]])),
        (
            7,
            vector(&[
                [counted(b"memory"), vec![2, 0]].concat(),
                [counted(b"draw_background"), vec![0, 3]].concat(),
            ]),
        ),
        (10, vector(&[counted(&code)])),
        (
            11,
            vector(&[[vec![0, 0x41, 0, END], counted(&names)].concat()]),
        ),
        (0, [counted(b"gmnb.theme"), frame].concat()),
    ])
}
