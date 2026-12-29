//! Luau values into [`ThemeValue`]s: raw reads only (no script code runs).
//!
//! The walk keeps the tables it is inside on a stack of its own, each in
//! Luau's registry: not on Rust's stack, nor in mlua's own few thousand
//! slots, so a value may nest as deep, and hold as many values, as the
//! theme's heap holds. A table inside itself (a cycle) is refused: a
//! [`ThemeValue`] can't be one.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;

use mlua::{Function, Lua, LuaString, RegistryKey, Table, Value};

use crate::engine::Engine;
use crate::error::classify;
use crate::value::{At, Node};
use crate::{FunctionHandle, ThemeError, ThemeValue};

/// What a function met in a value becomes.
pub(crate) enum Functions<'a> {
    /// A hook of `engine`'s (the same function met twice: one handle).
    Hooks(&'a Engine),
    /// Refused: a draw call's argument holds none.
    Refused,
}

pub(crate) fn convert(engine: &Engine, value: Value) -> Result<ThemeValue, ThemeError> {
    read(engine.lua(), value, Functions::Hooks(engine))
}

/// `value` as a [`ThemeValue`], read as [`ThemeValue`] says, functions in
/// it made what `functions` says.
pub(crate) fn read(
    lua: &Lua,
    value: Value,
    functions: Functions<'_>,
) -> Result<ThemeValue, ThemeError> {
    // (What a hook that returns nothing gives, each frame: no list is made.)
    if value.is_nil() {
        return Ok(ThemeValue::default());
    }
    let mut r = Reader {
        lua,
        functions,
        made: ThemeValue::default(),
        handles: HashMap::new(),
        open: Vec::new(),
        inside: HashSet::new(),
    };
    match r.walk(value) {
        Ok(top) => Ok(r.made.finished(top)),
        Err(fail) => {
            let path: Vec<&Seg> = r.open.iter().filter_map(|o| o.at.as_ref()).collect();
            Err(fail.located(&path))
        }
    }
}

struct Reader<'a> {
    lua: &'a Lua,
    functions: Functions<'a>,
    /// What is read, what a table holds before the table.
    made: ThemeValue,
    /// Functions already given a handle in this conversion.
    handles: HashMap<*const c_void, FunctionHandle>,
    /// The tables being read, outermost first.
    open: Vec<Open>,
    /// Their addresses: one met again is a cycle.
    inside: HashSet<*const c_void>,
}

/// A table being read.
struct Open {
    /// The table, kept in the registry while it is read.
    table: RegistryKey,
    address: *const c_void,
    children: Children,
    /// Where the child being read is in it.
    at: Option<Seg>,
}

enum Children {
    /// A list of `n`, read from 1.
    List { n: usize, out: Vec<At> },
    /// A table's keys, in order, and what was read of them.
    Table {
        keys: std::vec::IntoIter<String>,
        out: BTreeMap<String, At>,
    },
}

impl Reader<'_> {
    /// Reads `root`: where it is in what was made.
    fn walk(&mut self, root: Value) -> Result<At, Fail> {
        let mut next = Some(root);
        loop {
            let node = match next.take() {
                Some(Value::Table(t)) => self.open(t)?,
                Some(other) => Some(self.leaf(other)?),
                None => None,
            };
            let mut done = node.map(|node| self.made.add(node));
            // Hand what is done to the table it is in, and find the next
            // child: the walk is over when no table is open.
            loop {
                let Some(top) = self.open.last_mut() else {
                    return Ok(done.unwrap_or_default());
                };
                if let Some(v) = done.take() {
                    match (&mut top.children, top.at.take()) {
                        (Children::List { out, .. }, _) => out.push(v),
                        (Children::Table { out, .. }, Some(Seg::Key(k))) => {
                            out.insert(k, v);
                        }
                        (Children::Table { .. }, _) => {}
                    }
                }
                let at = match &mut top.children {
                    Children::List { n, out } if out.len() < *n => Some(Seg::Index(out.len() + 1)),
                    Children::List { .. } => None,
                    Children::Table { keys, .. } => keys.next().map(Seg::Key),
                };
                match at {
                    Some(at) => {
                        let table: Table =
                            self.lua.registry_value(&top.table).map_err(Fail::Lua)?;
                        let child = match &at {
                            Seg::Index(i) => table.raw_get::<Value>(*i),
                            Seg::Key(k) => table.raw_get::<Value>(k.as_str()),
                        }
                        .map_err(Fail::Lua)?;
                        top.at = Some(at);
                        next = Some(child);
                        break;
                    }
                    None => {
                        let Some(closed) = self.open.pop() else {
                            return Ok(At::default());
                        };
                        self.inside.remove(&closed.address);
                        let _ = self.lua.remove_registry_value(closed.table);
                        done = Some(self.made.add(match closed.children {
                            Children::List { out, .. } => Node::Array(out),
                            Children::Table { out, .. } => Node::Map(out),
                        }));
                    }
                }
            }
        }
    }

    /// Starts reading table `t`: its keys are read and checked, and it is
    /// opened. `Some`: the empty table, done at once.
    fn open(&mut self, t: Table) -> Result<Option<Node>, Fail> {
        let address = t.to_pointer();
        if self.inside.contains(&address) {
            return Err(Fail::unsupported("a table inside itself (a cycle)".into()));
        }
        // Its keys, raw, nothing of it kept but their bytes and numbers (so
        // that a table of any size takes no more of mlua's own slots).
        let mut count = 0usize;
        let mut names: Vec<Vec<u8>> = Vec::new();
        let mut indices: Vec<i64> = Vec::new();
        let mut wrong: Option<Fail> = None;
        t.for_each::<Value, Value>(|k, _| {
            count += 1;
            match k {
                Value::String(s) => names.push(s.as_bytes().to_vec()),
                Value::Integer(i) => indices.push(i),
                Value::Number(_) => {
                    wrong.get_or_insert_with(|| {
                        Fail::unsupported("a table key that is a number but not a whole one".into())
                    });
                }
                other => {
                    wrong.get_or_insert_with(|| {
                        Fail::unsupported(format!("a table key of type {}", other.type_name()))
                    });
                }
            }
            Ok(())
        })
        .map_err(Fail::Lua)?;
        if let Some(fail) = wrong {
            return Err(fail);
        }
        if count == 0 {
            return Ok(Some(Node::Map(BTreeMap::new())));
        }
        let children = if names.is_empty() {
            // (Keys are unique: all of 1 to n, and n of them, are each.)
            let outside = |i: &i64| u64::try_from(*i).map_or(true, |i| i < 1 || i > count as u64);
            if indices.iter().any(outside) {
                return Err(Fail::unsupported(
                    "an array whose keys aren't 1 to n (a hole, or a start other than 1)".into(),
                ));
            }
            Children::List {
                n: count,
                out: Vec::with_capacity(count),
            }
        } else if names.len() < count {
            return Err(Fail::unsupported(
                "a table with both array entries and string keys".into(),
            ));
        } else {
            let mut keys = Vec::with_capacity(names.len());
            for name in names {
                match String::from_utf8(name) {
                    Ok(k) => keys.push(k),
                    Err(_) => return Err(Fail::unsupported("a string that isn't UTF-8".into())),
                }
            }
            // In key order, so that the first error reported doesn't depend
            // on the table's layout.
            keys.sort();
            Children::Table {
                keys: keys.into_iter(),
                out: BTreeMap::new(),
            }
        };
        let table = self.lua.create_registry_value(t).map_err(Fail::Lua)?;
        self.inside.insert(address);
        self.open.push(Open {
            table,
            address,
            children,
            at: None,
        });
        Ok(None)
    }

    fn leaf(&mut self, v: Value) -> Result<Node, Fail> {
        Ok(match v {
            Value::Nil => Node::Nil,
            Value::Boolean(b) => Node::Bool(b),
            Value::Integer(i) => Node::Int(i),
            Value::Number(n) if n.is_finite() => Node::Number(n),
            Value::Number(n) => {
                return Err(Fail::unsupported(format!(
                    "the number {n} (only finite numbers are taken)"
                )));
            }
            Value::String(s) => Node::String(string(&s)?),
            Value::Function(f) => Node::Function(self.function(f)?),
            other => return Err(Fail::unsupported(format!("a {} value", other.type_name()))),
        })
    }

    fn function(&mut self, f: Function) -> Result<FunctionHandle, Fail> {
        let Functions::Hooks(engine) = self.functions else {
            return Err(Fail::unsupported("a function".into()));
        };
        let p = f.to_pointer();
        if let Some(h) = self.handles.get(&p) {
            return Ok(h.clone());
        }
        let h = engine.handle(f).map_err(Fail::Lua)?;
        self.handles.insert(p, h.clone());
        Ok(h)
    }
}

fn string(s: &LuaString) -> Result<String, Fail> {
    match std::str::from_utf8(&s.as_bytes()) {
        Ok(s) => Ok(s.to_owned()),
        Err(_) => Err(Fail::unsupported("a string that isn't UTF-8".into())),
    }
}

/// A conversion failure.
enum Fail {
    Unsupported(String),
    /// Raised by mlua.
    Lua(mlua::Error),
}

enum Seg {
    Key(String),
    Index(usize),
}

impl Fail {
    fn unsupported(m: String) -> Self {
        Fail::Unsupported(m)
    }

    /// The error, saying where in the value (`path`, outermost first) it is.
    fn located(self, path: &[&Seg]) -> ThemeError {
        match self {
            Fail::Unsupported(m) => {
                let mut s = m;
                s.push_str(" at value");
                for seg in path {
                    match seg {
                        Seg::Key(k) if is_plain(k) => {
                            s.push('.');
                            s.push_str(k);
                        }
                        Seg::Key(k) => s.push_str(&format!("[{k:?}]")),
                        Seg::Index(i) => s.push_str(&format!("[{i}]")),
                    }
                }
                ThemeError::Unsupported(s)
            }
            Fail::Lua(e) => classify(&e),
        }
    }
}

fn is_plain(k: &str) -> bool {
    let mut c = k.chars();
    c.next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && c.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use crate::{Engine, Given, ThemeError, ThemeValue};

    fn load(source: &str) -> Result<ThemeValue, ThemeError> {
        Engine::new().unwrap().load("=t", source)
    }

    /// A table nests as deep as Luau makes it, and holds as many values:
    /// the walk keeps its tables in the registry, not on Rust's stack or in
    /// mlua's own slots (a few thousand: a table of 20,000 strings held one
    /// each before).
    #[test]
    fn a_table_nests_as_deep_and_holds_as_much_as_luau_makes_it() {
        const DEEP: usize = 200_000;
        let v = load(&format!(
            "local t = {{ k = 'end' }} for i = 1, {DEEP} do t = {{ t }} end return t"
        ))
        .unwrap();
        let mut depth = 0;
        let mut at = v.given();
        while let Given::Array(list) = at {
            depth += 1;
            [at] = list.exactly().unwrap();
        }
        assert_eq!(depth, DEEP);
        assert_eq!(at.get("k").and_then(Given::as_str), Some("end"));
        let wide = load(
            "local t = {} for i = 1, 20000 do t[i] = { name = 'n' .. i, tag = tostring(i) } end \
             return t",
        )
        .unwrap();
        let Given::Array(list) = wide.given() else {
            panic!("{:?}", wide.type_name())
        };
        assert_eq!(list.len(), 20_000);
        let last = list.iter().last().unwrap();
        assert_eq!(last.get("name").and_then(Given::as_str), Some("n20000"));
    }

    /// A table inside itself, however deep, is refused, saying where; the
    /// same table met twice on two paths is read twice.
    #[test]
    fn a_cycle_is_refused_and_a_shared_table_read_twice() {
        let e = load("local t = { a = { b = {} } } t.a.b.c = t return t").unwrap_err();
        assert!(
            e.to_string()
                .contains("a table inside itself (a cycle) at value.a.b.c"),
            "{e}"
        );
        let e = load(
            "local root = {} local t = root for i = 1, 50000 do t[1] = {} t = t[1] end \
             t[1] = root return root",
        )
        .unwrap_err();
        assert!(
            e.to_string().contains("a table inside itself (a cycle)"),
            "{e}"
        );
        let v = load("local s = { 1, 2 } return { x = s, y = s }").unwrap();
        assert_eq!(v.get("x"), v.get("y"));
    }

    /// What can't be read is refused as before, and where.
    #[test]
    fn what_has_no_host_form_is_refused_where_it_is() {
        for (source, words) in [
            (
                "return { a = { 1, 2, x = 3 } }",
                "both array entries and string keys at value.a",
            ),
            ("return { { 1, nil, 3 } }", "aren't 1 to n"),
            ("return { [1.5] = true }", "a number but not a whole one"),
            ("return { [true] = 1 }", "a table key of type boolean"),
            (
                "return { list = { 0/0 } }",
                "only finite numbers are taken) at value.list[1]",
            ),
            (
                "return { ['a b'] = { vector.create(1, 2, 3) } }",
                "a vector value at value[\"a b\"][1]",
            ),
        ] {
            let e = load(source).unwrap_err().to_string();
            assert!(e.contains(words), "{source}: {e}");
        }
    }
}
