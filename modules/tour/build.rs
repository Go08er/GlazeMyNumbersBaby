//! The theme table (src/table.rs) is written here, on the host, with the
//! SDK's own encoder, into `$OUT_DIR/theme.rs`: src/lib.rs includes it as
//! the module's `gmnb.theme` section, which GMNB reads without compiling the
//! module (Settings lists a theme by it).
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
    let mut buf = vec![0u8; 1 << 16];
    let mut e = Encoder::growing(&mut buf, GROW);
    table::theme(&mut e);
    let section = e
        .finish()
        .expect("the theme table (src/table.rs) is malformed: not one whole value");
    let bytes: Vec<String> = section.iter().map(u8::to_string).collect();
    let rust = format!(
        "/// The theme table: the module's `gmnb.theme` section.\n\
         #[unsafe(link_section = \"gmnb.theme\")]\n\
         #[allow(dead_code)]\n\
         static THEME: [u8; {}] = [{}];\n",
        section.len(),
        bytes.join(",")
    );
    std::fs::write(Path::new(&out).join("theme.rs"), rust).expect("written");
}
