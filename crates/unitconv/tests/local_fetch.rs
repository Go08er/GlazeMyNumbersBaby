//! The currency fetch against a server of the test's own on the loopback
//! interface (no real host): the client's whole HTTP path, with the TLS
//! stack's plain-HTTP side, bad bodies, and a stalled peer.
#![cfg(feature = "network")]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use unitconv::currency::{CurrencyDataSource, FetchConfig, fetch_latest_with};
use unitconv::{Command, ConverterMode, UnitConverterViewModel};

const V2_RATES: &str = include_str!("fixtures/frankfurter_v2_rates.json");
const V2_CURRENCIES: &str = include_str!("fixtures/frankfurter_v2_currencies.json");
const V1_LATEST: &str = include_str!("fixtures/frankfurter_v1_latest.json");
const V1_CURRENCIES: &str = include_str!("fixtures/frankfurter_v1_currencies.json");

/// Serves `handler(path)` -> (status, body) to every connection until the
/// test ends (the thread is left to the process).
fn serve(handler: fn(&str) -> (u16, String)) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    thread::spawn(move || {
        for s in l.incoming().flatten() {
            thread::spawn(move || answer(s, handler));
        }
    });
    format!("http://{addr}")
}

fn answer(mut s: TcpStream, handler: fn(&str) -> (u16, String)) {
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut buf = Vec::new();
    let mut b = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut b) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&b[..n]),
        }
    }
    let req = String::from_utf8_lossy(&buf);
    let path = req.split_whitespace().nth(1).unwrap_or("").to_owned();
    let (status, body) = handler(&path);
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body.as_bytes());
}

fn cfg(root: String) -> FetchConfig {
    FetchConfig {
        api_root: root,
        timeout: Duration::from_secs(3),
        ..Default::default()
    }
}

fn only_v2(path: &str) -> (u16, String) {
    if path.starts_with("/v2/rates") {
        (200, V2_RATES.to_owned())
    } else if path == "/v2/currencies" {
        (200, V2_CURRENCIES.to_owned())
    } else {
        (404, String::new())
    }
}

fn only_v1(path: &str) -> (u16, String) {
    if path.starts_with("/v1/latest") {
        (200, V1_LATEST.to_owned())
    } else if path == "/v1/currencies" {
        (200, V1_CURRENCIES.to_owned())
    } else {
        (404, String::new())
    }
}

#[test]
fn v2_over_loopback() {
    let root = serve(only_v2);
    let s = fetch_latest_with(&cfg(root)).expect("v2");
    assert_eq!(s.base, "USD");
    assert!(s.rate("EUR").is_some_and(|r| r.rate > 0.0));
}

#[test]
fn v1_fallback_when_v2_is_missing() {
    let root = serve(only_v1);
    let s = fetch_latest_with(&cfg(root)).expect("v1 fallback");
    assert!(s.rate("EUR").is_some());
}

/// Currency with Kenyan shillings above, `lower` below, and 1000 typed.
fn a_thousand_with_shillings(lower: &str, in_lower: bool) -> UnitConverterViewModel {
    let mut vm = UnitConverterViewModel::default();
    vm.set_current_mode(ConverterMode::Currency);
    let id = |code: &str| {
        vm.units()
            .iter()
            .find(|u| u.abbreviation == code)
            .unwrap()
            .id
    };
    let (first, second) = (id("KES"), id(lower));
    vm.set_unit1(first);
    vm.set_unit2(second);
    if in_lower {
        vm.activate_value2();
    }
    for digit in [1, 0, 0, 0] {
        vm.button_pressed(Command::from_digit(digit).unwrap());
    }
    vm
}

/// v1 names no Kenyan shillings, v2 does. Without them the rates in use stay,
/// with their date; the amount never changes its currency.
#[test]
fn rates_without_a_chosen_currency_are_not_taken() {
    let (v1, v2) = (serve(only_v1), serve(only_v2));
    for (lower, in_lower) in [("EUR", false), ("USD", true)] {
        let mut vm = a_thousand_with_shillings(lower, in_lower);
        let shown = |vm: &UnitConverterViewModel| {
            let units = [vm.unit1(), vm.unit2()].map(|u| u.unwrap().abbreviation.clone());
            (units, vm.value1().to_owned(), vm.value2().to_owned())
        };
        let (before, time) = (shown(&vm), vm.currency_timestamp().to_owned());

        assert!(vm.start_automatic_currency_fetch());
        vm.finish_currency_fetch(fetch_latest_with(&cfg(v1.clone())));
        assert!(!vm.currency_data_load_failed(), "nobody asked for it");
        assert!(vm.start_currency_refresh());
        vm.finish_currency_fetch(fetch_latest_with(&cfg(v1.clone())));
        assert!(vm.currency_data_load_failed());
        assert_eq!(shown(&vm), before);
        assert_eq!(vm.currency_timestamp(), time);
        assert_eq!(vm.currency_data_source(), Some(CurrencyDataSource::Bundled));

        assert!(vm.start_currency_refresh());
        vm.finish_currency_fetch(fetch_latest_with(&cfg(v2.clone())));
        assert!(!vm.currency_data_load_failed());
        assert_eq!(vm.currency_data_source(), Some(CurrencyDataSource::Web));
        let after = shown(&vm);
        assert_eq!(after.0, before.0);
        let typed = if in_lower { after.2 } else { after.1 };
        assert_eq!(typed, "1,000");
    }
}

/// Once the currency v1 lacks is no longer chosen, its rates are taken.
#[test]
fn another_choice_after_a_refusal_lets_the_rates_in() {
    let v1 = serve(only_v1);
    let mut vm = a_thousand_with_shillings("EUR", false);
    assert!(vm.start_currency_refresh());
    vm.finish_currency_fetch(fetch_latest_with(&cfg(v1.clone())));
    assert_eq!(vm.currency_data_source(), Some(CurrencyDataSource::Bundled));

    let dollar = vm.units().iter().find(|u| u.abbreviation == "USD");
    vm.set_unit1(dollar.unwrap().id);
    assert!(vm.start_currency_refresh());
    vm.finish_currency_fetch(fetch_latest_with(&cfg(v1)));
    assert!(!vm.currency_data_load_failed());
    assert_eq!(vm.currency_data_source(), Some(CurrencyDataSource::Web));
    let codes = [vm.unit1(), vm.unit2()].map(|u| u.unwrap().abbreviation.as_str());
    assert_eq!(codes, ["USD", "EUR"]);
    assert_eq!(vm.value1(), "1,000");
}

#[test]
fn errors_and_garbage_are_errors_not_hangs() {
    let t = Instant::now();
    let root = serve(|_| (500, "no".into()));
    assert!(fetch_latest_with(&cfg(root)).is_err());
    let root = serve(|_| (200, "not json".into()));
    assert!(fetch_latest_with(&cfg(root)).is_err());
    let root = serve(|_| (200, "x".repeat(9 * 1024 * 1024)));
    assert!(fetch_latest_with(&cfg(root)).is_err(), "over the 8 MiB cap");
    assert!(t.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_stalled_server_times_out() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    thread::spawn(move || {
        let mut held = Vec::new();
        for s in l.incoming().flatten() {
            held.push(s); // accept, never answer
        }
    });
    let t = Instant::now();
    let mut c = cfg(format!("http://{addr}"));
    c.timeout = Duration::from_secs(1);
    assert!(fetch_latest_with(&c).is_err());
    // (The two requests, at the 20 s they have by default, would take 40.)
    assert!(t.elapsed() < Duration::from_secs(15), "{:?}", t.elapsed());
}
