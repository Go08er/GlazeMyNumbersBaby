//! Everything GMNB and DGMNB share that isn't drawing: navigation modes,
//! key layouts, the keyboard map and the access keys, a text field's undo
//! history, the date pickers' calendar, settings storage, colour maths,
//! graph session persistence, the rules of Graphing's variable field and a
//! little desktop integration (D-Bus, time
//! zone, the language's decimal separator).
//!
//! The calculator engines themselves live in their own crates (`calcvm`,
//! `unitconv`, `datecalc`, `graphing`); this crate is the layer between
//! them and a UI toolkit, so each twin only has to render and route input.

pub mod access;
pub mod calendar;
pub mod color;
pub mod converter;
pub mod cut;
pub mod dbus;
pub mod dirs;
pub mod graph;
pub mod history;
pub mod icons;
pub mod input;
pub mod keys;
pub mod locale;
pub mod metrics;
pub mod modes;
pub mod palette;
pub mod plots;
pub mod settings;
pub mod tz;
pub mod variable;

pub use input::{Key, KeyPress, Named};
pub use modes::{Group, PageKind, ViewMode};
