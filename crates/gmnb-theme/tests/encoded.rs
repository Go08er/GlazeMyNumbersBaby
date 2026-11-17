//! The value encoding of the WebAssembly-only experiment
//! (docs/experiment-wasm-only.md, "Values"): what the SDK's encoder
//! (modules/sdk/src/value.rs, the very file a theme's module and its build
//! script use) writes, the host reads back as Luau's converter would read
//! the same Luau value; and what the encoder can't write whole, it doesn't
//! hand over at all.
use std::collections::BTreeMap;

use gmnb_theme::encoded::decode;
use gmnb_theme::{Limits, ThemeValue};

#[path = "../../../modules/sdk/src/value.rs"]
#[allow(dead_code)]
mod sdk;

use sdk::Encoder;

fn map(entries: &[(&str, ThemeValue)]) -> ThemeValue {
    ThemeValue::Map(
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    )
}

#[test]
fn what_the_sdk_writes_the_host_reads_as_luau_values() {
    let mut buf = vec![0u8; 4096];
    let mut e = Encoder::new(&mut buf);
    e.table();
    e.key("name").str("Aurora");
    e.key("api").number(1.0);
    e.key("id").int(13);
    e.key("half").number(0.5);
    e.key("zero").number(-0.0);
    e.key("on").bool(true);
    e.key("off").bool(false);
    e.key("rate").list().number(0.92).number(1.09).end();
    e.key("empty").list().end();
    e.key("none").table().end();
    // A glide: a list with a named field, as a recipe's.
    e.key("glide")
        .table()
        .key("1")
        .str("B6")
        .key("2")
        .str("E6")
        .key("time")
        .number(0.028)
        .end();
    e.end();
    let frame = e.finish().expect("one whole value").to_vec();
    let got = decode(&frame, &Limits::default()).unwrap();
    let zero = match got.get("zero") {
        Some(ThemeValue::Number(z)) => z.to_bits(),
        other => panic!("{other:?}"),
    };
    assert_eq!(zero, (-0.0f64).to_bits(), "-0.0 stays a number");
    assert_eq!(
        got,
        map(&[
            ("name", ThemeValue::String("Aurora".into())),
            ("api", ThemeValue::Int(1)),
            ("id", ThemeValue::Int(13)),
            ("half", ThemeValue::Number(0.5)),
            ("zero", ThemeValue::Number(-0.0)),
            ("on", ThemeValue::Bool(true)),
            ("off", ThemeValue::Bool(false)),
            (
                "rate",
                ThemeValue::Array(vec![ThemeValue::Number(0.92), ThemeValue::Number(1.09)])
            ),
            ("empty", ThemeValue::Map(BTreeMap::new())),
            ("none", ThemeValue::Map(BTreeMap::new())),
            (
                "glide",
                map(&[
                    ("1", ThemeValue::String("B6".into())),
                    ("2", ThemeValue::String("E6".into())),
                    ("time", ThemeValue::Number(0.028)),
                ])
            ),
        ])
    );
    // Nil alone (a hook with nothing to say).
    let mut buf = [0u8; 8];
    let mut e = Encoder::new(&mut buf);
    e.nil();
    assert_eq!(
        decode(e.finish().unwrap(), &Limits::default()).unwrap(),
        ThemeValue::Nil
    );
}

#[test]
fn what_the_sdk_cant_write_whole_it_doesnt_hand_over() {
    let finished = |f: &dyn Fn(&mut Encoder)| {
        let mut buf = [0u8; 64];
        let mut e = Encoder::new(&mut buf);
        f(&mut e);
        e.finish().map(<[u8]>::to_vec)
    };
    assert!(
        finished(&|e| {
            e.str("fits");
        })
        .is_some()
    );
    for (case, f) in [
        ("nothing", &(|_: &mut Encoder| {}) as &dyn Fn(&mut Encoder)),
        ("two values", &|e| {
            e.bool(true).bool(false);
        }),
        ("unclosed", &|e| {
            e.list().bool(true);
        }),
        ("closed twice", &|e| {
            e.list().end().end();
        }),
        ("a value with no key", &|e| {
            e.table().bool(true).end();
        }),
        ("a key with no value", &|e| {
            e.table().key("k").end();
        }),
        ("a key in a list", &|e| {
            e.list().key("k").bool(true).end();
        }),
        ("too long for the buffer", &|e| {
            e.str(&"x".repeat(100));
        }),
        ("too deep", &|e| {
            for _ in 0..33 {
                e.list();
            }
            for _ in 0..33 {
                e.end();
            }
        }),
    ] {
        assert!(finished(f).is_none(), "{case}");
    }
    let mut tiny = [0u8; 3];
    assert!(Encoder::new(&mut tiny).nil().finish().is_none());
}
