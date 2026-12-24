mod common;

use common::{run_bin, stdout_string};

fn calc(expr: &str) -> (i32, String) {
    let out = run_bin(&["--calc", expr]);
    (
        out.status.code().unwrap_or(-1),
        stdout_string(&out).trim().to_string(),
    )
}

#[test]
fn calc_cli_exact_values() {
    let cases: &[(&str, &str)] = &[
        ("2+3*4", "14"),
        ("(1+2)*3", "9"),
        ("2^3^2", "512"),
        ("sqrt(16)", "4"),
        ("10/4", "2.5"),
        ("-2^2", "-4"),
        ("2(3+4)", "14"),
        ("1e3", "1000"),
        ("0.1+0.2", "0.3"),
        ("pi*2", "6.28318530718"),
        ("e^1", "2.71828182846"),
        ("atan2(1,1)", "0.785398163397"),
        ("hypot(3,4)", "5"),
        ("round(2.5)", "3"),
        ("round(-2.5)", "-3"),
        ("log(100)", "2"),
        ("log2(1024)", "10"),
        ("sin(pi/2)", "1"),
        ("sqrt(16)+pi", "7.14159265359"),
    ];
    for (expr, want) in cases {
        let (code, out) = calc(expr);
        assert_eq!(code, 0, "expr={expr} out={out}");
        assert_eq!(&out, want, "expr={expr}");
    }
}

#[test]
fn calc_cli_three_state_exit_codes() {
    for expr in [
        "7-Zip", "pi", "2", "C++", "x86", "foo(1)", "", "-3", "SQRT(16)",
    ] {
        let (code, out) = calc(expr);
        assert_eq!(code, 2, "expr={expr:?} out={out}");
        assert_eq!(out, "NOT_EXPR", "expr={expr:?}");
    }

    for expr in ["1/0", "2+", "sqrt(-1)", "ln(0)", "10%0", "2+*3", "sin(1,2)"] {
        let (code, out) = calc(expr);
        assert_eq!(code, 1, "expr={expr:?} out={out}");
        assert!(out.starts_with("ERROR: "), "expr={expr:?} out={out}");
        assert!(
            out.is_ascii(),
            "CLI error output must be pure ASCII: {out:?}"
        );
    }
}

#[test]
fn calc_cli_error_reasons_are_english() {
    assert_eq!(calc("1/0").1, "ERROR: division by zero");
    assert_eq!(calc("10%0").1, "ERROR: modulo by zero");
    assert_eq!(calc("sqrt(-1)").1, "ERROR: sqrt of negative number");
    assert_eq!(calc("ln(0)").1, "ERROR: ln of non-positive number");
    assert_eq!(calc("2+").1, "ERROR: incomplete expression");
    assert_eq!(calc("pow(2)").1, "ERROR: wrong number of arguments");
}

#[test]
fn calc_cli_missing_expression_is_not_expr() {
    let out = run_bin(&["--calc"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(stdout_string(&out).trim(), "NOT_EXPR");
}

#[test]
fn calc_cli_does_not_spawn_gui_or_hang() {
    // The command must finish promptly; `output()` would block forever if it
    // accidentally opened a window instead of using the CLI path.
    let (code, out) = calc("1+1");
    assert_eq!(code, 0);
    assert_eq!(out, "2");
}
