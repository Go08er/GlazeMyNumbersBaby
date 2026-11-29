//! Aurora's light and grain are modules/field's and modules/grain's own
//! code, the very source that builds light.wasm and grain.wasm. Each is
//! included here as a module (src/lib.rs), less what only a crate's root
//! may have: its inner attributes and docs (`#![…]`, `//!`), and its panic
//! handler (a theme has one, the SDK's).
//!
//! And its theme table (src/table.rs, the experiment's M2), written here on
//! the host with the SDK's own encoder (modules/sdk/src/value.rs) into
//! `$OUT_DIR/theme.bin`: src/lib.rs embeds it as the module's `gmnb.theme`
//! section, which the host reads without compiling the module.
use std::path::Path;

#[path = "../sdk/src/value.rs"]
#[allow(dead_code)]
mod value;

#[path = "src/table.rs"]
#[allow(dead_code)]
mod table;

use value::{Encoder, Grow};

/// Room for a table larger than the buffer it starts in, as much as it needs:
/// the heap's (leaked: this script ends once the table is written).
const GROW: Grow = Grow {
    take: |least| vec![0; least].leak(),
    give_back: |_| {},
};

fn main() {
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    for file in ["src/table.rs", "../sdk/src/value.rs"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let mut buf = vec![0u8; 1 << 20];
    let mut e = Encoder::growing(&mut buf, GROW);
    table::theme(&mut e);
    let section = e
        .finish()
        .expect("Aurora's table (src/table.rs) is malformed: not one whole value");
    let bytes: Vec<String> = section.iter().map(u8::to_string).collect();
    let rust = format!(
        "/// The theme table: the module's `gmnb.theme` section (kept by\n\
         /// the linker as a custom section; nothing reads it here).\n\
         #[unsafe(link_section = \"gmnb.theme\")]\n\
         #[allow(dead_code)]\n\
         static THEME: [u8; {}] = [{}];\n",
        section.len(),
        bytes.join(",")
    );
    std::fs::write(Path::new(&out).join("theme.rs"), rust).expect("written");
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
