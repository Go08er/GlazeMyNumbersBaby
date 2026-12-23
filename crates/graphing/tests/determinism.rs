//! The same function always gets the same analysis: certificates and panel
//! rows are byte-identical between runs. (Every limit in the certifier and
//! the simplifier is a count — of evaluations, e-graph nodes, rounds — never
//! a time, so a busy machine makes no difference.)

use graphing::analysis::analyze_str;
use graphing::certify::{DEFAULT_BUDGET, certify_text};
use graphing::compile::CompileOptions;

/// Ordinary functions, ones that need the simplifier (holes, identities)
/// and ones that run its derivative trees, plus shifted and scaled forms.
const FUNCTIONS: &[&str] = &[
    "x^2",
    "x^3-2x+1/(x-1)",
    "sin(x)",
    "tan(x)",
    "1/x",
    "ln(x)",
    "sqrt(x)",
    "e^x",
    "(x^2-1)/(x-1)",
    "x^x",
    "sin(x)/x",
    "x*e^(-x)",
    "atan(1/x)",
    "e^(-1/x^2)",
    "1/(1+e^x)",
    "x*ln(x)",
    "tan(x)*cos(x)",
    "cos(x)^2/cos(x)^2",
    "abs(x)",
    "x*abs(x)",
    "sqrt(1/x)",
    "coth(x)",
    "(x-1000)^2+3",
    "sin(x/1000)",
    "1/(x^2+0.000001)",
    "exp(-(x-100)^2)+exp(-x^2)",
];

/// Everything one analysis produces, as text.
fn run(src: &str) -> String {
    let cert = certify_text(src, CompileOptions::default(), DEFAULT_BUDGET, None)
        .map(|a| serde_json::to_string(&a).expect("certificate serialises"))
        .unwrap_or_else(|e| format!("error: {e}"));
    let panel = format!("{:?}", analyze_str(&format!("y={src}")));
    format!("{cert}\n{panel}")
}

#[test]
fn analyses_are_identical_run_to_run() {
    for f in FUNCTIONS {
        assert_eq!(run(f), run(f), "y={f}: the second run differs");
    }
}
