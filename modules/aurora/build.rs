//! Aurora's light and grain are modules/field's and modules/grain's own
//! code, the very source that builds light.wasm and grain.wasm. Each is
//! included here as a module (src/lib.rs), less what only a crate's root
//! may have: its inner attributes and docs (`#![…]`, `//!`), and its panic
//! handler (a theme has one, the SDK's).
use std::path::Path;

fn main() {
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    for name in ["field", "grain"] {
        let src = Path::new("..").join(name).join("src").join("lib.rs");
        println!("cargo:rerun-if-changed={}", src.display());
        let text = std::fs::read_to_string(&src).expect("the module's source");
        let mut kept = String::with_capacity(text.len());
        let mut in_handler = false;
        let mut handlers = 0;
        for line in text.lines() {
            if in_handler {
                // The handler ends at the first `}` in the first column.
                if line == "}" {
                    in_handler = false;
                }
                continue;
            }
            let t = line.trim_start();
            if t.starts_with("//!") || t.starts_with("#![") {
                continue;
            }
            if t == "#[panic_handler]" {
                in_handler = true;
                handlers += 1;
                continue;
            }
            kept.push_str(line);
            kept.push('\n');
        }
        assert_eq!(handlers, 1, "{name}: one panic handler, left out");
        std::fs::write(Path::new(&out).join(format!("{name}.rs")), kept).expect("written");
    }
}
