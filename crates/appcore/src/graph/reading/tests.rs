use super::*;
use crate::graph::new_graph;

fn line(text: &str, separator: char) -> EquationLine {
    let mut g = new_graph(separator);
    let id = g.add_equation(text);
    let mut line = EquationLine::new(&g, id).unwrap_or_else(|| panic!("no line for {text}"));
    line.fit(0, |_| true);
    line
}

#[test]
fn all_notes_on_a_relation_keep_the_head_and_each_side() {
    let opts = new_graph(',').parse_options();
    let text = "f(x)=min(1,5)x+log(2,8)";
    let eq = Equation::parse_with(text, opts).unwrap();
    READS.set(0);
    let source = Source::new(&eq);
    assert_eq!(READS.get(), 0, "the graph already read both sides");
    for (shown, ok) in [
        ("f(x)=min(1;5)x+log(2;8)", true),
        ("g(x)=min(1;5)x+log(2;8)", false),
        ("f(x)=min(1;5)x+log((2,8))", false),
    ] {
        assert_eq!(
            source.valid(0..source.text.len(), shown, Meaning::Original(&source)),
            ok,
            "{shown}"
        );
    }
    let mut note = line(text, ',');
    note.fit(text.len(), |_| true);
    assert!(note.full.contains("min((1,5))"));
    assert!(note.full.contains("log((2,8))"));
}

#[test]
fn the_entire_edited_equation_must_have_the_intended_tree() {
    // A decimal point forces a join. A non-grouping gap forces the
    // implicit product, including its original precedence.
    for (language, original, wanted, good, bad) in [
        (
            ',',
            "min 1 000,5",
            "min 1000.5",
            "min((1000,5))",
            "min(1000,5)",
        ),
        (
            ',',
            "log 2 500,8",
            "log 2500.8",
            "log((2500,8))",
            "log(2500,8)",
        ),
        (
            '.',
            "sin -2 500",
            "sin -2\t500",
            "sin -2 (500)",
            "sin -2*500",
        ),
        (
            ',',
            "min(sin² 1,5x)",
            "min(sin² 1.5x)",
            "min(sin²((1,5)x))",
            "min(sin² (1,5)x)",
        ),
        (
            ',',
            "min(sin -1,5x²)",
            "min(sin -1.5x²)",
            "min(sin -(1,5)x²)",
            "min(sin -+(1,5)x²)",
        ),
        (
            ',',
            "max(1,2 345)",
            "max(1.2*345)",
            "max((1,2) 345)",
            "max((1,2345))",
        ),
        (
            ',',
            "min(log 2,8)+min(1,5)",
            "min(log 2.8)+min(1,5)",
            "min(log((2,8)))+min(1,5)",
            "min(log (2,8))+min(1,5)",
        ),
        (
            '.',
            "y=1/2 500x",
            "y=1/2\t500x",
            "y=1/2 (500)x",
            "y=1/(2*500x)",
        ),
    ] {
        let opts = new_graph(language).parse_options();
        let text: Vec<_> = original.chars().collect();
        for (shown, ok) in [(good, true), (bad, false)] {
            let expected = parse_input(wanted, opts).unwrap();
            let target = Meaning::Alternative(&expected);
            assert_eq!(
                checked(&text, opts, 0..text.len(), shown, target),
                ok,
                "{shown}"
            );
        }
    }
    assert!(!line("root(8,5,3)+", ',').full.contains("root("));
    assert!(!line("sin -2 500", '.').full.contains("type 2*500"));
    assert!(!line("min 1 000,5", ',').full.contains("min(1000,5)"));
}

#[test]
fn a_proposed_split_must_make_the_whole_line_an_equation() {
    for (text, expected) in [
        ("root(8,5,3)=1", "Use ; between inputs"),
        ("x=root(8,5,3)=x", "Use ; between inputs"),
        ("y=root(8,5,3)", "Use root(8,5;3) or root(8;5,3)"),
    ] {
        READS.set(0);
        assert_eq!(line(text, ',').full, expected, "{text}");
        // Each proposed call on its own and in place.
        assert_eq!(READS.get(), 4, "{text}");
    }
}

#[test]
fn a_quote_cannot_borrow_digits_or_a_name_from_the_field() {
    for lang in ['.', ','] {
        let mut n = line("1 000/2 500", lang);
        let second = "Read as 1000/(2500). Or type 1000/2 (500)";
        assert!(n.fit(7, |_| true).starts_with(second));
        assert!(n.full.ends_with(second));
        assert_eq!(
            line("a_sin/2 500", lang).full,
            "Read as a_sin/(2500). Or type a_sin/2 (500)"
        );
        assert_eq!(
            line("1/0 500", lang).full,
            "Read as 1/(0500). Or type 1/0 (500)"
        );
        for (input, quote, offer) in [
            ("1 000/2 500", "000/(2500)", "000/2 (500)"),
            ("a_sin/2 500", "sin/(2500)", "sin/2 (500)"),
        ] {
            let opts = new_graph(lang).parse_options();
            let eq = Equation::parse_with(input, opts).unwrap();
            let source = Source::new(&eq);
            let part = 2..source.text.len();
            assert!(!source.valid(part.clone(), quote, Meaning::Original(&source)));
            let other = input.replace("2 500", "2\t500");
            assert!(source.offer(part, &other, offer.into(), None).is_none());
        }
    }
}

#[test]
fn an_offer_can_fit_when_the_reading_does_not() {
    let long = format!("{}2 3", " ".repeat(997));
    for lang in ['.', ','] {
        assert_eq!(
            line("sin 2 3", lang).full,
            "Space 2 separates factors. Remove the space for sin 23"
        );
        assert_eq!(
            line(&long, lang).full,
            "Space 998 separates factors. Remove the space for 23"
        );
        let opts = new_graph(lang).parse_options();
        let tree = |s| parse_input(s, opts).unwrap().sides;
        assert_ne!(tree("sin 2 × 3"), tree("sin 2 3"));
        assert_eq!(tree("sin(2 × 3)"), tree("sin 2 3"));
        assert_eq!(tree("sin 23"), tree("sin(23)"));
    }
}

#[test]
fn a_mixed_spelling_explains_two_arguments_even_for_a_fixed_pair() {
    for (lang, input, message) in [
        ('.', "log(1,234.5)", "Read as log(1;234.5). Try log(1234.5)"),
        (
            ',',
            "log(1.234,5)",
            "Read as log(1,234;5). Try log((1234,5))",
        ),
        (
            ',',
            "log(1,234.5)",
            "Read as log(1;234,5). Try log((1234,5))",
        ),
        ('.', "root(1,234.5)", "Read as root(1;234.5)"),
        (',', "root(1.234,5)", "Read as root(1,234;5)"),
    ] {
        assert_eq!(line(input, lang).full, message, "{input}");
    }
}

#[test]
fn the_selected_call_and_an_inner_edit_must_fit_on_their_own() {
    let mut pair = line("min(log 2,8)+min(1,5)", ',');
    assert_eq!(
        pair.fit(0, |_| true),
        "Read as min(log 2;8). Try min(log((2,8))) (+1 more)"
    );
    let full = format!("{}min(1,2,3)+max(4,5,6)", " ".repeat(979));
    assert_eq!(full.len(), super::super::MAX_EQUATION_CHARS);
    assert!(line(&full, ',').fit(0, |_| true).contains("Try min(1,2;3)"));
    let deep = format!("{}max(1,5,log(2,8)){}", "(".repeat(97), ")".repeat(97));
    let mut nested = line(&deep, ',');
    assert!(nested.full.contains("Try max(1,5;log(2;8))"));
    assert!(!nested.fit(110, |_| true).contains("log((2,8))"));
    assert!(nested.full.ends_with("Log base 2 of 8"));
}

#[test]
fn a_group_after_the_new_decimal_becomes_a_factor() {
    for gap in [" ", "\u{a0}", "\u{202f}", "\u{2009}"] {
        let input = format!("max(1,2{gap}345)");
        assert_eq!(
            line(&input, ',').full,
            "Read as max(1;2345). Try max((1,2) 345)"
        );
        assert_eq!(
            line(&input, '.').full,
            "Read as max(1;2345). Try max(1.2 345)"
        );
    }
    for input in ["max(1 000,2 345)", "max(1,2 345 678)"] {
        let message = line(input, ',').full;
        let (_, edit) = message.split_once(". Try ").unwrap();
        let opts = new_graph(',').parse_options();
        let expected = input.replace(',', ".");
        assert_eq!(
            parse_input(edit, opts).unwrap().sides,
            parse_input(&expected, opts).unwrap().sides
        );
    }
}

#[test]
fn signs_and_powers_stay_on_the_bare_call() {
    assert_eq!(
        line("min(sin -1,5x²)", ',').full,
        "Read as min(sin -1;5x²). Try min(sin -(1,5)x²)"
    );
    // Only the shorter of the two spellings fits back in this field.
    let signed = format!("{:998}", "min(sin -1,5x)");
    assert!(line(&signed, ',').full.ends_with("Try min(sin -(1,5)x)"));
    for language in ['.', ','] {
        assert_eq!(
            line("sin -2 500", language).full,
            "Read as sin -(2500). Or type sin -(2*500)"
        );
    }
    for power in ["²", "^2"] {
        let text = format!("min(sin{power} 1,5x)");
        let edit = format!("min(sin{power}((1,5)x))");
        assert!(line(&text, ',').full.ends_with(&format!("Try {edit}")));
    }
}

#[test]
fn readings_and_complete_edits() {
    for (text, expected) in [
        ("log(2,8)", "Log base 2 of 8. For 2,8 type log((2,8))"),
        ("log(1,5)", "Log base 1 of 5. For 1,5 type log((1,5))"),
        ("min(1,5)", "Read as min(1;5). Try min((1,5))"),
        ("max(1,5)", "Read as max(1;5). Try max((1,5))"),
        ("min(1,2,3)", "Read as min(1;2;3). Try min(1,2;3)"),
        ("log(2,8x)", "Read as log(2;8x). Try log((2,8)x)"),
        ("min(log 2,8)", "Read as min(log 2;8). Try min(log((2,8)))"),
        (
            "min(sin 1,5x)",
            "Read as min(sin 1;5x). Try min(sin((1,5)x))",
        ),
        (
            "max(1,5;log(2,8))",
            "Log base 2 of 8. For 2,8 type log((2,8))",
        ),
        ("root(8,5,3)", "Use root(8,5;3) or root(8;5,3)"),
        ("root(8,5,3,2)", "Read as root(8,5;3,2)"),
        ("1 000x", "Read as 1000x. For a product type 1*000*x"),
        ("2 500", "Read as 2500. For a product type 2*500"),
        ("2 3x", "Read as 2 × 3 × x. Remove the space for 23x"),
        ("1 234,5", "Read as 1234,5. For a product type 1*234,5"),
        ("max(1 000,5)", "Read as max(1000;5). Try max((1000,5))"),
        ("log(2 000,8)", "Read as log(2000;8). Try log((2000,8))"),
        ("1/2 500x", "Read as 1/(2500x). Or type 1/2 (500)x"),
        ("sin 2 500", "Read as sin(2500). Or type sin(2*500)"),
        (
            "min 1 000,5",
            "Read as min((1000,5)). Or type min((1*000,5))",
        ),
        (
            "log 2 500,8",
            "Read as log((2500,8)). Or type log((2*500,8))",
        ),
        ("log_2 8 000", "Read as log_2(8000). Or type log_2(8*000)"),
        ("1.25 / 2 500", "Read as 1.25/(2500). Or type 1.25/2 (500)"),
        ("sin 2 500x^2", "Read as 2500. Or type 2 (500)"),
        ("8 mod 2 500", "Read as 2500. Or type 2 (500)"),
        ("x^2 500", "Read as x^2500. Or type x^2 (500)"),
        ("log(2,8)+1/0", "Cannot divide by zero"),
    ] {
        let shown = line(text, ',').fit(0, |_| true);
        assert_eq!(shown, expected, "{text}");
        for mark in [" type ", ". Try ", "Remove the space for "] {
            if let Some((_, edit)) = shown.split_once(mark) {
                let mut g = new_graph(',');
                let id = g.add_equation(edit);
                assert!(g.error(id).is_none(), "{edit}");
                assert!(EquationLine::new(&g, id).is_none(), "{edit}");
            }
        }
    }
    for (text, expected) in [
        ("log(2 000,8)", "Read as log(2000;8). Try log(2000.8)"),
        ("max(1 000,5)", "Read as max(1000;5). Try max(1000.5)"),
    ] {
        assert_eq!(line(text, '.').full, expected);
    }
}

#[test]
fn a_product_of_decimals_has_no_join_suggestion() {
    let nested = line("min(1.2 3.4,5,6)", ',');
    assert!(nested.full.contains("Read as 1.2 × 3.4"));
    assert!(!nested.full.contains("1.23.4"));
    let mut beside = line("log(2,8)+1,2 3.4", ',');
    beside.fit(12, |_| true);
    assert!(beside.full.contains("For 2,8 type log((2,8))"));
    assert!(!beside.full.contains("1,23.4"));
}

#[test]
fn preserve_input_and_actions_when_a_reading_is_shown() {
    for separator in [',', '.'] {
        let mut graph = new_graph(separator);
        graph.set_literal_digits(Some(14));
        for text in [
            "1.5x",
            "sin(1.5x)",
            "log(2.8)",
            "min(1.5,2)",
            "root(8.5,3)",
            "log(2;8)",
        ] {
            let id = graph.add_equation(&crate::input::single_line(text));
            assert_eq!(graph.text(id), Some(text));
            assert!(graph.error(id).is_none());
            assert!(EquationLine::new(&graph, id).is_none(), "{text}");
        }
        let id = graph.add_equation("log(2,8)");
        assert_eq!(EquationLine::new(&graph, id).is_some(), separator == ',');
        assert!(graph.graphable_ids().contains(&id));
        graph.set_equation_text(id, &crate::input::single_line("2\t500\n1,2"));
        assert_eq!(graph.text(id), Some("2 500"));
        assert_eq!(graph.evaluate(id, 0.0), Some(2500.0));
        graph.set_line_enabled(id, false);
        assert_eq!(
            EquationLine::new(&graph, id).unwrap().full,
            "Read as 2500. For a product type 2*500"
        );
        graph.set_equation_text(id, "x");
        assert!(EquationLine::new(&graph, id).is_none());
    }
}

#[test]
fn long_lists_follow_the_nearest_comma_without_reparsing() {
    let input = format!("max({}1)", "1,".repeat(497));
    let mut note = line(&input, ',');
    for i in [1, 2, 250, 497] {
        let at = 3 + 2 * i;
        assert_eq!(
            note.fit(at, |s| s.len() <= 45),
            format!("Comma {i} separates inputs (+496 more)")
        );
    }
    assert_eq!(note.fit(997, |s| s.len() <= 25), "Comma 497 (+496 more)");
}

#[test]
fn an_unvisited_call_mentions_the_groups_its_full_reading_will_explain() {
    let log = "Log base 2 of 8. For 2,8 type log((2,8))";
    for (text, short, full) in [
        (
            "max(1 000,5)+log(2,8)",
            "Space 1 joins digits. Comma 1 separates inputs",
            "Read as max(1000;5). Try max((1000,5))",
        ),
        (
            "max(1,2 345)+log(2,8)",
            "Comma 1 separates inputs. Space 1 joins digits",
            "Read as max(1;2345). Try max((1,2) 345)",
        ),
    ] {
        let mut graph = new_graph(',');
        let id = graph.add_equation(text);
        let mut note = EquationLine::new(&graph, id).unwrap();
        note.fit(text.len(), |_| true);
        assert_eq!(note.full, format!("{short}\n{log}"));
        note.fit(0, |_| true);
        assert_eq!(note.full, format!("{full}\n{log}"));
        assert_eq!(note.fit(0, |s| s.len() <= 18), "Comma 1 (+1 more)");
    }
}

#[test]
fn short_lines_follow_the_caret_without_cutting_an_edit() {
    let mut n = line("log(2,8)+min(1,5)", ',');
    assert_eq!(
        n.full,
        "Log base 2 of 8. For 2,8 type log((2,8))\nComma 2 separates inputs"
    );
    let fits = |s: &str| s.len() <= 32;
    assert_eq!(n.fit(4, fits), "Log base 2 of 8 (+1 more)");
    assert_eq!(n.fit(14, fits), "Read as min(1;5) (+1 more)");
    assert_eq!(
        n.full,
        "Log base 2 of 8. For 2,8 type log((2,8))\nRead as min(1;5). Try min((1,5))"
    );
    let mut long = line(&format!("log(2,8+{})", "1".repeat(160)), ',');
    assert_eq!(long.fit(0, fits), "Comma 1 separates inputs");
    let mut space = line(&format!("1{}", " 000".repeat(30)), '.');
    assert_eq!(space.fit(0, fits), "Space 1 joins digits");
    let full = format!("{}log(2,8)", " ".repeat(992));
    assert_eq!(line(&full, ',').full, "Log base 2 of 8");
    let nested = format!("{}log(2,8){}", "(".repeat(98), ")".repeat(98));
    assert_eq!(line(&nested, ',').full, "Log base 2 of 8");
}

#[test]
fn only_the_selected_note_is_read_and_only_once() {
    let sums = ["max(1,2)"; 111].join("+");
    let groups = format!("y=   {}", ["1 000"; 166].join("+"));
    for (lang, text, notes, reads) in [
        ('.', groups.clone(), 166, 5),
        (',', groups, 166, 5),
        (',', sums.clone(), 111, 5),
        (',', "max(1,2,3)".repeat(100), 100, 5),
        (',', format!("y={sums}"), 111, 5),
        (
            ',',
            format!("{:1000}", "y=min(sin 1,5x)+min(sin 1,5x)"),
            2,
            7,
        ),
    ] {
        let mut graph = new_graph(lang);
        let id = graph.add_equation(&text);
        READS.set(0);
        let mut line = EquationLine::new(&graph, id).unwrap();
        line.fit(text.len(), |_| true);
        assert_eq!(READS.replace(0), reads, "{text}");
        assert_eq!(line.full.lines().count(), notes);
        assert_eq!(line.full.matches("Read as ").count(), 1);
        assert!(line.full.lines().last().unwrap().starts_with("Read as "));
        line.fit(0, |_| true);
        assert_eq!(READS.replace(0), reads, "{text}");
        assert_eq!(line.full.matches("Read as ").count(), 2);
        line.fit(text.len(), |_| false);
        line.fit(0, |_| true);
        assert_eq!(READS.get(), 0);
    }
}

#[test]
fn a_refresh_keeps_visited_notes_only_for_the_same_text_and_options() {
    let text = "1 000+max(1,2)";
    let mut graph = new_graph(',');
    let id = graph.add_equation(text);
    let mut cached = Some(line(text, ','));
    cached.as_mut().unwrap().fit(text.len(), |_| true);
    READS.set(0);
    EquationLine::refresh(&mut cached, &graph, id);
    cached.as_mut().unwrap().fit(0, |_| true);
    assert_eq!(READS.get(), 0);
    assert!(cached.as_ref().unwrap().full.contains("Try max((1,2))"));
    let mut point = new_graph('.');
    let id = point.add_equation(text);
    EquationLine::refresh(&mut cached, &point, id);
    assert_eq!(
        cached.as_ref().unwrap().full,
        "Read as 1000. For a product type 1*000"
    );
    point.set_equation_text(id, "x");
    EquationLine::refresh(&mut cached, &point, id);
    assert!(cached.is_none());
}
