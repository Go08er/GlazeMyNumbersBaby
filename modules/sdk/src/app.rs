//! What a theme asks of the app itself: `gmnb.api`, `gmnb.warn`.
use crate::imports as host;

/// `gmnb.api`: the API version of the running app (1).
pub fn api() -> i32 {
    unsafe { host::api() }
}

/// `gmnb.warn(message)` (and `print`): a line of the theme's log, which
/// GMNB prints and Settings shows.
pub fn warn(message: &str) {
    crate::print(message)
}
