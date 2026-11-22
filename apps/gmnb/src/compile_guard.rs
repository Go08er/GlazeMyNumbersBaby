//! The guard against a compile that ends GMNB (Claude's seventeenth review,
//! modules, 17-CB1): a theme whose modules' compile ended GMNB (a compiler
//! asking for more memory than GMNB's ceiling, the process aborted) ended
//! it at every start after, the theme being the one saved, and GMNB
//! couldn't be started to choose another. The check before compiling
//! (`gmnb_theme::module`) bounds what it knows of; the guard catches
//! whatever else might.
//!
//! Before each compile GMNB starts (at start, chosen in Settings,
//! reloaded, a module changed), it writes in
//! `$XDG_STATE_HOME/gmnb/compiling` the theme and the hashes of the
//! modules it compiles; the compile's thread takes it away as the compile
//! ends, whatever it came to, and GMNB ending as it should takes away its
//! own. GMNB starting with a theme whose marker is there, with the same
//! hashes, ended while it compiled them: it doesn't compile them again,
//! but shows the base look, the theme failed with [`NOTE`]. Choosing a
//! theme or Reload clears it (and compiles, as any choice does). A marker
//! for another theme, or other modules (one rebuilt), is written over.
//! A screenshot's run, which saves nothing, and the app's own tests keep
//! none.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a theme whose last compile ended GMNB says.
pub const NOTE: &str = "GMNB quit while compiling this theme's modules last time; choose it \
                        again or Reload to try once more";

/// Where the marker is, once this run keeps one.
static MARKER: OnceLock<PathBuf> = OnceLock::new();

/// A marker this run wrote is in place (its compile hasn't ended): the one
/// GMNB ending as it should takes away, and the one a choice leaves.
static OURS: AtomicBool = AtomicBool::new(false);

/// This run keeps its marker in `dir` (GMNB's state folder).
pub fn keep_in(dir: &Path) {
    let _ = MARKER.set(dir.join("compiling"));
}

/// What the marker says of a compile of `theme`'s modules (`hashes`).
fn text(theme: &str, hashes: &[u64]) -> String {
    let mut text = format!("{theme}\n");
    for hash in hashes {
        text.push_str(&format!("{hash:016x}\n"));
    }
    text
}

/// A compile of `theme`'s modules (`hashes`, as the job has them) starts.
pub fn compiling(theme: &str, hashes: &[u64]) {
    let Some(marker) = MARKER.get() else { return };
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    OURS.store(true, Ordering::SeqCst);
    let _ = std::fs::write(marker, text(theme, hashes));
}

/// The compile ended, whatever it came to (on its thread, before what it
/// made is handed over: the compile that waited for it writes its own
/// after).
pub fn ended() {
    let Some(marker) = MARKER.get() else { return };
    OURS.store(false, Ordering::SeqCst);
    let _ = std::fs::remove_file(marker);
}

/// Whether the last run ended as it compiled these modules of `theme`.
pub fn quit_compiling(theme: &str, hashes: &[u64]) -> bool {
    MARKER
        .get()
        .is_some_and(|marker| matches(marker, theme, hashes))
}

fn matches(marker: &Path, theme: &str, hashes: &[u64]) -> bool {
    std::fs::read_to_string(marker).is_ok_and(|was| was == text(theme, hashes))
}

/// A theme chosen or reloaded: the last run's marker goes. (One of this
/// run's, its compile running, stays till that ends.)
pub fn chosen() {
    if let Some(marker) = MARKER.get()
        && !OURS.load(Ordering::SeqCst)
    {
        let _ = std::fs::remove_file(marker);
    }
}

/// GMNB ends as it should: a compile it left running didn't end it. The
/// last run's marker, which this run honoured and nobody cleared, stays.
pub fn quit() {
    if OURS.load(Ordering::SeqCst) {
        ended();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_names_its_theme_and_its_modules() {
        let dir = std::env::temp_dir().join(format!("gmnb-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("compiling");
        std::fs::write(&marker, text("aurora", &[1, 0xfeed])).unwrap();
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap(),
            "aurora\n0000000000000001\n000000000000feed\n"
        );
        assert!(matches(&marker, "aurora", &[1, 0xfeed]));
        // Another theme, a module rebuilt, one more or one fewer: compiled.
        assert!(!matches(&marker, "swirls", &[1, 0xfeed]));
        assert!(!matches(&marker, "aurora", &[2, 0xfeed]));
        assert!(!matches(&marker, "aurora", &[1]));
        assert!(!matches(&marker, "aurora", &[1, 0xfeed, 3]));
        // (A theme's id holds no newline: its line is never taken for a
        // hash's, nor a hash's for part of it.)
        assert!(!gmnb_theme::theme::valid_id("aurora\n0000000000000001"));
        std::fs::remove_file(&marker).unwrap();
        assert!(!matches(&marker, "aurora", &[1, 0xfeed]));
        let _ = std::fs::remove_dir(&dir);
    }
}
