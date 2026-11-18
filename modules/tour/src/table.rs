// The tour's table: a name. Its background is its export.

use super::Encoder;

pub fn theme(e: &mut Encoder) {
    e.table();
    e.key("api").number(1.0);
    e.key("name").str("Tour");
    e.end();
}
