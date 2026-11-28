//! Prints the function analysis panel for each equation given on the
//! command line, e.g. `cargo run -p graphing --example kgf -- "y = x^2" "tan(x)"`.
//!
//! `--deg`, `--grad` set the angle unit (radians otherwise); `--digits=N`
//! rounds each number typed to N significant digits on entry, as the apps'
//! digit setting does.

use graphing::Equation;
use graphing::analysis::{AnalysisError, KeyGraphFeatures, analyze};
use graphing::compile::CompileOptions;
use graphing::functions::TrigUnit;

fn print(k: &KeyGraphFeatures) {
    if let Some(e) = k.analysis_error_string() {
        println!("   {e}");
        return;
    }
    for item in k.items() {
        if item.grid_items.is_empty() {
            println!("   {:<22} {}", item.title, item.display_items.join(" | "));
        } else {
            let rows: Vec<String> = item
                .grid_items
                .iter()
                .map(|g| format!("{} {}", g.expression, g.direction))
                .collect();
            println!("   {:<22} {}", item.title, rows.join(" | "));
        }
        if !item.note.is_empty() {
            println!("   {:<22} ({})", "", item.note);
        }
    }
}

/// `--digits=N`: each number typed rounded to N significant digits on
/// entry (`ParseOptions::literal_digits`; the apps' default is 14).
fn digits(args: &[String]) -> Option<u8> {
    args.iter()
        .find_map(|a| a.strip_prefix("--digits="))
        .map(|n| n.parse().expect("--digits=N, N a number of digits"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let trig_unit = if args.iter().any(|a| a == "--deg") {
        TrigUnit::Degrees
    } else if args.iter().any(|a| a == "--grad") {
        TrigUnit::Grads
    } else {
        TrigUnit::Radians
    };
    let opts = CompileOptions {
        trig_unit,
        ..CompileOptions::default()
    };
    let parse = graphing::lexer::ParseOptions {
        literal_digits: digits(&args),
        ..Default::default()
    };
    for a in args.iter().filter(|a| !a.starts_with("--")) {
        let t = std::time::Instant::now();
        let k = match Equation::parse_with(a, parse) {
            Ok(eq) => analyze(&eq, &opts),
            Err(_) => KeyGraphFeatures::error(AnalysisError::AnalysisCouldNotBePerformed),
        };
        let dt = t.elapsed();
        println!("== {a}   ({:.1} ms)", dt.as_secs_f64() * 1e3);
        print(&k);
    }
}
