use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

/// A value a script handed the host, converted (by [`Engine::convert`],
/// [`Engine::load`] and [`Engine::call`]):
///
/// - Luau numbers are doubles. One that is a whole number in `i64`'s range
///   is an [`Int`](ThemeValue::Int) (mlua's rule, so `-0.0` stays a
///   `Number`); any other finite one a [`Number`](ThemeValue::Number). NaN
///   and the infinities are an error ([`ThemeError::Unsupported`]), not
///   `Nil`, so a theme that divides by zero hears about it.
/// - A table is read raw: no metamethod runs and a metatable is ignored. One
///   whose keys are exactly `1..=n` is an [`Array`](ThemeValue::Array); one
///   with only string keys a [`Map`](ThemeValue::Map), in key order. The
///   empty table is an empty `Map`. Anything else is an error: mixed
///   tables (array entries and string keys), arrays with holes or not
///   starting at 1, other kinds of keys, and a table inside itself (a
///   cycle). The same table reached twice by different paths (not inside
///   itself) is converted twice.
/// - Strings and map keys must be UTF-8.
/// - A function is a [`FunctionHandle`]; the same function reached twice in
///   one conversion is one handle.
/// - Anything else (vectors, buffers, coroutines, userdata) is an error.
///
/// A value may nest as deep, and hold as many values, as memory holds:
/// what walks it (reading it, dropping, copying, comparing and writing it)
/// keeps a stack of its own, never Rust's.
///
/// [`Engine::convert`]: crate::Engine::convert
/// [`Engine::load`]: crate::Engine::load
/// [`Engine::call`]: crate::Engine::call
/// [`ThemeError::Unsupported`]: crate::ThemeError::Unsupported
#[derive(Default)]
pub enum ThemeValue {
    #[default]
    Nil,
    Bool(bool),
    Int(i64),
    /// Finite.
    Number(f64),
    String(String),
    Array(Vec<ThemeValue>),
    Map(BTreeMap<String, ThemeValue>),
    Function(FunctionHandle),
}

impl ThemeValue {
    /// A number, whole or not.
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            ThemeValue::Int(i) => Some(i as f64),
            ThemeValue::Number(n) => Some(n),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            ThemeValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_function(&self) -> Option<&FunctionHandle> {
        match self {
            ThemeValue::Function(f) => Some(f),
            _ => None,
        }
    }

    /// A map's entry.
    pub fn get(&self, key: &str) -> Option<&ThemeValue> {
        match self {
            ThemeValue::Map(m) => m.get(key),
            _ => None,
        }
    }

    /// Luau's name for the kind of value.
    pub fn type_name(&self) -> &'static str {
        match self {
            ThemeValue::Nil => "nil",
            ThemeValue::Bool(_) => "boolean",
            ThemeValue::Int(_) | ThemeValue::Number(_) => "number",
            ThemeValue::String(_) => "string",
            ThemeValue::Array(_) | ThemeValue::Map(_) => "table",
            ThemeValue::Function(_) => "function",
        }
    }
}

/// What is left to walk of a list or a table met inside a value, in order:
/// the walks below keep these on a stack of their own, not Rust's, so a
/// value may nest as deep as it does.
enum Items<'a> {
    List(std::slice::Iter<'a, ThemeValue>),
    Table(std::collections::btree_map::Iter<'a, String, ThemeValue>),
}

impl<'a> Items<'a> {
    /// Of `v`, if it is a list or a table that holds anything.
    fn of(v: &'a ThemeValue) -> Option<Items<'a>> {
        match v {
            ThemeValue::Array(a) if !a.is_empty() => Some(Items::List(a.iter())),
            ThemeValue::Map(m) if !m.is_empty() => Some(Items::Table(m.iter())),
            _ => None,
        }
    }

    /// The next entry: its key (none in a list) and its value.
    fn next(&mut self) -> Option<(Option<&'a String>, &'a ThemeValue)> {
        match self {
            Items::List(it) => it.next().map(|v| (None, v)),
            Items::Table(it) => it.next().map(|(k, v)| (Some(k), v)),
        }
    }
}

/// Whether `v` holds other values.
fn holds(v: &ThemeValue) -> bool {
    match v {
        ThemeValue::Array(a) => !a.is_empty(),
        ThemeValue::Map(m) => !m.is_empty(),
        _ => false,
    }
}

/// Dropped from a stack of its own: a deep value is no deep recursion.
impl Drop for ThemeValue {
    fn drop(&mut self) {
        let mut stack: Vec<ThemeValue> = match self {
            ThemeValue::Array(a) if a.iter().any(holds) => std::mem::take(a),
            ThemeValue::Map(m) if m.values().any(holds) => {
                std::mem::take(m).into_values().collect()
            }
            _ => return,
        };
        while let Some(mut v) = stack.pop() {
            match &mut v {
                ThemeValue::Array(a) => stack.append(a),
                ThemeValue::Map(m) => stack.extend(std::mem::take(m).into_values()),
                _ => {}
            }
            // `v` holds nothing now: its own drop ends at once.
        }
    }
}

/// Copied from a stack of its own, as it is dropped.
impl Clone for ThemeValue {
    fn clone(&self) -> Self {
        enum Made {
            List(Vec<ThemeValue>),
            Table(BTreeMap<String, ThemeValue>, String),
        }
        let mut stack: Vec<(Items<'_>, Made)> = Vec::new();
        let mut next = Some(self);
        loop {
            let mut done = None;
            if let Some(v) = next.take() {
                match (Items::of(v), v) {
                    (Some(items), ThemeValue::Array(a)) => {
                        stack.push((items, Made::List(Vec::with_capacity(a.len()))));
                    }
                    (Some(items), _) => {
                        stack.push((items, Made::Table(BTreeMap::new(), String::new())))
                    }
                    (None, v) => done = Some(v.shallow()),
                }
            }
            loop {
                let Some((items, made)) = stack.last_mut() else {
                    return done.unwrap_or_default();
                };
                if let Some(v) = done.take() {
                    match made {
                        Made::List(out) => out.push(v),
                        Made::Table(out, key) => {
                            out.insert(std::mem::take(key), v);
                        }
                    }
                }
                match items.next() {
                    Some((key, v)) => {
                        if let (Made::Table(_, at), Some(key)) = (made, key) {
                            *at = key.clone();
                        }
                        next = Some(v);
                        break;
                    }
                    None => {
                        done = stack.pop().map(|(_, made)| match made {
                            Made::List(out) => ThemeValue::Array(out),
                            Made::Table(out, _) => ThemeValue::Map(out),
                        });
                    }
                }
            }
        }
    }
}

impl ThemeValue {
    /// A copy of a value that holds no other (a list or a table copied
    /// is empty).
    fn shallow(&self) -> ThemeValue {
        match self {
            ThemeValue::Nil => ThemeValue::Nil,
            ThemeValue::Bool(b) => ThemeValue::Bool(*b),
            ThemeValue::Int(i) => ThemeValue::Int(*i),
            ThemeValue::Number(n) => ThemeValue::Number(*n),
            ThemeValue::String(s) => ThemeValue::String(s.clone()),
            ThemeValue::Function(h) => ThemeValue::Function(h.clone()),
            ThemeValue::Array(_) => ThemeValue::Array(Vec::new()),
            ThemeValue::Map(_) => ThemeValue::Map(BTreeMap::new()),
        }
    }
}

/// Functions are equal when they are the same handle; everything else by
/// value. Compared from a stack of its own.
impl PartialEq for ThemeValue {
    fn eq(&self, other: &Self) -> bool {
        use ThemeValue::*;
        let mut pending = vec![(self, other)];
        while let Some(pair) = pending.pop() {
            match pair {
                (Nil, Nil) => {}
                (Bool(a), Bool(b)) if a == b => {}
                (Int(a), Int(b)) if a == b => {}
                (Number(a), Number(b)) if a == b => {}
                (String(a), String(b)) if a == b => {}
                (Function(a), Function(b)) if Rc::ptr_eq(&a.0, &b.0) => {}
                (Array(a), Array(b)) if a.len() == b.len() => pending.extend(a.iter().zip(b)),
                (Map(a), Map(b)) if a.len() == b.len() => {
                    for ((ka, va), (kb, vb)) in a.iter().zip(b) {
                        if ka != kb {
                            return false;
                        }
                        pending.push((va, vb));
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

/// As `#[derive(Debug)]` writes it on one line (`Map({"a": Int(1)})`),
/// from a stack of its own.
impl fmt::Debug for ThemeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut stack: Vec<(Items<'_>, bool)> = Vec::new();
        let mut next = Some(self);
        loop {
            if let Some(v) = next.take() {
                match v {
                    ThemeValue::Nil => f.write_str("Nil")?,
                    ThemeValue::Bool(b) => write!(f, "Bool({b:?})")?,
                    ThemeValue::Int(i) => write!(f, "Int({i:?})")?,
                    ThemeValue::Number(n) => write!(f, "Number({n:?})")?,
                    ThemeValue::String(s) => write!(f, "String({s:?})")?,
                    ThemeValue::Function(h) => write!(f, "Function({h:?})")?,
                    ThemeValue::Array(a) => {
                        f.write_str("Array([")?;
                        stack.push((Items::List(a.iter()), true));
                    }
                    ThemeValue::Map(m) => {
                        f.write_str("Map({")?;
                        stack.push((Items::Table(m.iter()), true));
                    }
                }
            }
            loop {
                let Some((items, first)) = stack.last_mut() else {
                    return Ok(());
                };
                match items.next() {
                    Some((key, v)) => {
                        if !std::mem::replace(first, false) {
                            f.write_str(", ")?;
                        }
                        if let Some(key) = key {
                            write!(f, "{key:?}: ")?;
                        }
                        next = Some(v);
                        break;
                    }
                    None => {
                        let closing = match items {
                            Items::List(_) => "])",
                            Items::Table(_) => "})",
                        };
                        f.write_str(closing)?;
                        stack.pop();
                    }
                }
            }
        }
    }
}

/// Written as a Luau literal, one entry a line (for messages and theme
/// authors' tools), from a stack of its own.
impl fmt::Display for ThemeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pad = |f: &mut fmt::Formatter<'_>, n: usize| write!(f, "{:width$}", "", width = n * 2);
        let mut stack: Vec<Items<'_>> = Vec::new();
        let mut next = Some(self);
        loop {
            // Whether a value was written whole (it ends its line).
            let mut written = false;
            if let Some(v) = next.take() {
                match Items::of(v) {
                    Some(items) => {
                        f.write_str("{\n")?;
                        stack.push(items);
                    }
                    None => {
                        v.write_plain(f)?;
                        written = true;
                    }
                }
            }
            loop {
                let depth = stack.len();
                let Some(items) = stack.last_mut() else {
                    return Ok(());
                };
                if written {
                    f.write_str(",\n")?;
                }
                match items.next() {
                    Some((key, v)) => {
                        pad(f, depth)?;
                        match key {
                            Some(k) if is_name(k) => write!(f, "{k} = ")?,
                            Some(k) => write!(f, "[{k:?}] = ")?,
                            None => {}
                        }
                        next = Some(v);
                        break;
                    }
                    None => {
                        stack.pop();
                        pad(f, stack.len())?;
                        f.write_str("}")?;
                        written = true;
                    }
                }
            }
        }
    }
}

impl ThemeValue {
    /// A value that holds no other, as a Luau literal (a list or a table
    /// that is empty, `{}`).
    fn write_plain(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeValue::Nil => f.write_str("nil"),
            ThemeValue::Bool(b) => write!(f, "{b}"),
            ThemeValue::Int(i) => write!(f, "{i}"),
            ThemeValue::Number(n) => write!(f, "{n:?}"),
            ThemeValue::String(s) => write!(f, "{s:?}"),
            ThemeValue::Function(h) => write!(f, "<function {}>", h.label()),
            ThemeValue::Array(_) | ThemeValue::Map(_) => f.write_str("{}"),
        }
    }
}

/// Whether `s` can be written as a bare Luau field name.
fn is_name(s: &str) -> bool {
    const RESERVED: &[&str] = &[
        "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in",
        "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
    ];
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
        && !RESERVED.contains(&s)
}

/// A script function the host can call ([`Engine::call`]): a hook. It
/// lives in its engine's registry and only that engine calls it (another
/// refuses it); it may outlive the engine, harmlessly.
///
/// [`Engine::call`]: crate::Engine::call
#[derive(Clone)]
pub struct FunctionHandle(pub(crate) Rc<Hook>);

pub(crate) struct Hook {
    pub(crate) engine: u64,
    pub(crate) body: Body,
    pub(crate) label: String,
    /// Switched off: what it calls can't be had (an export of the theme's
    /// own module that it doesn't have as GMNB calls it).
    pub(crate) off: Cell<bool>,
}

/// What a hook is.
pub(crate) enum Body {
    /// A Luau function, in its engine's registry.
    Lua(mlua::RegistryKey),
    /// An export of the theme's own module (`theme.wasm`): the theme calls
    /// it ([`crate::theme`]), never the engine.
    Own(crate::wasm::Export),
}

impl FunctionHandle {
    /// A hook that is `export` of the theme's own module, the theme whose
    /// engine is `owner`'s: only that theme calls it (and no engine does: it
    /// is no Luau function).
    pub(crate) fn own(export: crate::wasm::Export, label: String, owner: u64) -> FunctionHandle {
        FunctionHandle(Rc::new(Hook {
            engine: owner,
            body: Body::Own(export),
            label,
            off: Cell::new(false),
        }))
    }

    /// The engine of the theme it is of.
    pub(crate) fn owner(&self) -> u64 {
        self.0.engine
    }

    /// The export of the theme's own module it is, if it is one.
    pub(crate) fn own_export(&self) -> Option<&crate::wasm::Export> {
        match &self.0.body {
            Body::Own(export) => Some(export),
            Body::Lua(_) => None,
        }
    }

    /// Switches it off (what it calls can't be had).
    pub(crate) fn switch_off(&self) {
        self.0.off.set(true);
    }

    /// Where the function was defined, for messages: its name if Luau knows
    /// it, and `source:line`.
    pub fn label(&self) -> &str {
        &self.0.label
    }

    /// Whether it is switched off: an export of the theme's own module that
    /// can't be called as GMNB calls it.
    pub fn is_disabled(&self) -> bool {
        self.0.off.get()
    }
}

impl fmt::Debug for FunctionHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<function {}>", self.label())
    }
}
