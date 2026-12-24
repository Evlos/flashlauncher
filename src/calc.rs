//! Mathematical expression evaluator shared by the UI input box and `--calc`.
//!
//! The launcher input is dual-use: it searches EXEs and evaluates expressions.
//! The recognition rules below are designed so that file names such as
//! `7-Zip`, `C++`, `x86`, `2` or `pi` never turn into bogus expression errors.
//!
//! Grammar (lowest to highest precedence):
//!   expr  := term (('+' | '-') term)*
//!   term  := unary (('*' | '/' | '%') unary | implicit-unary)*
//!   unary := ('+' | '-') unary | power
//!   power := atom ('^' unary)?               // right associative
//!   atom  := number | constant | func '(' args ')' | '(' expr ')'

/// Errors produced while evaluating an expression that *was* recognized as
/// one. `en` is ASCII (for `--calc`), `zh` is shown in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalcErrKind {
    Incomplete,
    Unexpected,
    UnknownName,
    BadArity,
    DivideByZero,
    ModByZero,
    Domain,
    TooDeep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalcError {
    pub kind: CalcErrKind,
    pub en: &'static str,
    pub zh: &'static str,
}

impl CalcError {
    const fn new(kind: CalcErrKind, en: &'static str, zh: &'static str) -> Self {
        Self { kind, en, zh }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalcOutcome {
    /// Not an expression: treat the input as a search term.
    NotExpression,
    Value(f64),
    Error(CalcError),
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Number(f64, bool), // value, has scientific exponent (e.g. 1e3)
    Ident(String),
    Op(char),
    LParen,
    RParen,
    Comma,
    Invalid,
    End,
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_part(c: char) -> bool {
    is_ident_start(c) || is_digit(c)
}

fn parse_number(text: &str) -> f64 {
    if let Ok(v) = text.parse::<f64>() {
        return v;
    }
    let patched = if text.ends_with('.') {
        format!("{text}0")
    } else if text.starts_with('.') {
        format!("0{text}")
    } else {
        return f64::NAN;
    };
    patched.parse::<f64>().unwrap_or(f64::NAN)
}

fn lex(input: &str) -> Vec<Tok> {
    let chars: Vec<char> = input.chars().collect();
    let n = chars.len();
    let mut out = Vec::with_capacity(n + 1);
    let mut i = 0;

    while i < n {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\r' || c == '\n' {
            i += 1;
            continue;
        }

        // Numbers: 123 / 1.5 / .5 / 1e3 / 2.5E-2
        if is_digit(c) || (c == '.' && i + 1 < n && is_digit(chars[i + 1])) {
            let start = i;
            let mut seen_dot = false;
            while i < n && (is_digit(chars[i]) || (chars[i] == '.' && !seen_dot)) {
                if chars[i] == '.' {
                    seen_dot = true;
                }
                i += 1;
            }
            // Exponent: 'e' must be followed by digits, otherwise it is Euler's e.
            let mut saw_exp = false;
            if i < n && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < n && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < n && is_digit(chars[j]) {
                    while j < n && is_digit(chars[j]) {
                        j += 1;
                    }
                    i = j;
                    saw_exp = true;
                }
            }
            let text: String = chars[start..i].iter().collect();
            out.push(Tok::Number(parse_number(&text), saw_exp));
            continue;
        }

        if is_ident_start(c) {
            let start = i;
            while i < n && is_ident_part(chars[i]) {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
            continue;
        }

        let tok = match c {
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            ',' => Tok::Comma,
            '+' | '-' | '*' | '/' | '%' | '^' => Tok::Op(c),
            _ => Tok::Invalid,
        };
        out.push(tok);
        i += 1;
    }

    out.push(Tok::End);
    out
}

// ---------------------------------------------------------------------------
// Detection: is this text an expression at all?
// ---------------------------------------------------------------------------
fn has_operator_or_call(toks: &[Tok]) -> bool {
    for (i, t) in toks.iter().enumerate() {
        match t {
            // 1e3 is itself an operation (1 * 10^3), not a bare number.
            Tok::Number(_, sci) if *sci => return true,
            Tok::Op('*') | Tok::Op('/') | Tok::Op('%') | Tok::Op('^') => return true,
            Tok::Op('+') | Tok::Op('-') => {
                if i > 0 && matches!(toks[i - 1], Tok::Number(_, _) | Tok::Ident(_) | Tok::RParen) {
                    return true;
                }
            }
            _ => {}
        }
    }
    for pair in toks.windows(2) {
        if matches!(pair[0], Tok::Ident(_)) && matches!(pair[1], Tok::LParen) {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Parser / evaluator
// ---------------------------------------------------------------------------
const MAX_DEPTH: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FnId {
    Sqrt,
    Abs,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Ln,
    Log,
    Log2,
    Exp,
    Floor,
    Ceil,
    Round,
    Sign,
    Pow,
    Atan2,
    Min,
    Max,
    Hypot,
}

fn lookup_func(name: &str) -> Option<(FnId, u8)> {
    Some(match name {
        "sqrt" => (FnId::Sqrt, 1),
        "abs" => (FnId::Abs, 1),
        "sin" => (FnId::Sin, 1),
        "cos" => (FnId::Cos, 1),
        "tan" => (FnId::Tan, 1),
        "asin" => (FnId::Asin, 1),
        "acos" => (FnId::Acos, 1),
        "atan" => (FnId::Atan, 1),
        "sinh" => (FnId::Sinh, 1),
        "cosh" => (FnId::Cosh, 1),
        "tanh" => (FnId::Tanh, 1),
        "ln" => (FnId::Ln, 1),
        "log" => (FnId::Log, 1),
        "log2" => (FnId::Log2, 1),
        "exp" => (FnId::Exp, 1),
        "floor" => (FnId::Floor, 1),
        "ceil" => (FnId::Ceil, 1),
        "round" => (FnId::Round, 1),
        "sign" => (FnId::Sign, 1),
        "pow" => (FnId::Pow, 2),
        "atan2" => (FnId::Atan2, 2),
        "min" => (FnId::Min, 2),
        "max" => (FnId::Max, 2),
        "hypot" => (FnId::Hypot, 2),
        _ => return None,
    })
}

fn lookup_const(name: &str) -> Option<f64> {
    match name {
        "pi" => Some(std::f64::consts::PI),
        "e" => Some(std::f64::consts::E),
        _ => None,
    }
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    err: Option<CalcError>,
    depth: u32,
}

impl Parser {
    fn new(toks: Vec<Tok>) -> Self {
        Self {
            toks,
            pos: 0,
            err: None,
            depth: 0,
        }
    }

    fn cur(&self) -> &Tok {
        &self.toks[self.pos]
    }

    fn advance(&mut self) {
        if !matches!(self.toks[self.pos], Tok::End) {
            self.pos += 1;
        }
    }

    fn fail(&mut self, kind: CalcErrKind, en: &'static str, zh: &'static str) {
        if self.err.is_none() {
            self.err = Some(CalcError::new(kind, en, zh));
        }
    }

    fn failed(&self) -> bool {
        self.err.is_some()
    }

    fn parse(&mut self) -> Option<f64> {
        let out = self.expr();
        if self.failed() {
            return None;
        }
        if !matches!(self.cur(), Tok::End) {
            self.fail(
                CalcErrKind::Unexpected,
                "unexpected trailing input",
                "末尾有多余内容",
            );
            return None;
        }
        if !out.is_finite() {
            self.fail(
                CalcErrKind::Domain,
                "result is not a finite number",
                "结果不是有效数字",
            );
            return None;
        }
        Some(out)
    }

    fn enter(&mut self) -> bool {
        if self.depth >= MAX_DEPTH {
            self.fail(
                CalcErrKind::TooDeep,
                "expression nested too deeply",
                "表达式嵌套过深",
            );
            return false;
        }
        self.depth += 1;
        true
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    // expr := term (('+'|'-') term)*
    fn expr(&mut self) -> f64 {
        if !self.enter() {
            return 0.0;
        }
        let mut v = self.term();
        if self.failed() {
            self.leave();
            return 0.0;
        }
        while let Tok::Op(op @ ('+' | '-')) = self.cur() {
            let plus = *op == '+';
            self.advance();
            let r = self.term();
            if self.failed() {
                self.leave();
                return 0.0;
            }
            v = if plus { v + r } else { v - r };
        }
        self.leave();
        v
    }

    // term := unary (('*'|'/'|'%') unary | implicit unary)*
    fn term(&mut self) -> f64 {
        let mut v = self.unary();
        if self.failed() {
            return 0.0;
        }
        loop {
            if let Tok::Op(op @ ('*' | '/' | '%')) = self.cur() {
                let op = *op;
                self.advance();
                let r = self.unary();
                if self.failed() {
                    return 0.0;
                }
                match op {
                    '*' => v *= r,
                    '/' => {
                        if r == 0.0 {
                            self.fail(CalcErrKind::DivideByZero, "division by zero", "除数为零");
                            return 0.0;
                        }
                        v /= r;
                    }
                    _ => {
                        if r == 0.0 {
                            self.fail(CalcErrKind::ModByZero, "modulo by zero", "模数为零");
                            return 0.0;
                        }
                        v %= r;
                    }
                }
                continue;
            }
            // Implicit multiplication: 2(3+4), 2pi
            if matches!(self.cur(), Tok::Number(_, _) | Tok::Ident(_) | Tok::LParen) {
                let r = self.unary();
                if self.failed() {
                    return 0.0;
                }
                v *= r;
                continue;
            }
            break;
        }
        v
    }

    // unary := ('+'|'-') unary | power
    fn unary(&mut self) -> f64 {
        if !self.enter() {
            return 0.0;
        }
        let result = if let Tok::Op(op @ ('+' | '-')) = self.cur() {
            let neg = *op == '-';
            self.advance();
            let v = self.unary();
            if self.failed() {
                self.leave();
                return 0.0;
            }
            if neg { -v } else { v }
        } else {
            self.power()
        };
        self.leave();
        result
    }

    // power := atom ('^' unary)?   (right associative, binds tighter than unary)
    fn power(&mut self) -> f64 {
        if !self.enter() {
            return 0.0;
        }
        let base = self.atom();
        if self.failed() {
            self.leave();
            return 0.0;
        }
        let result = if matches!(self.cur(), Tok::Op('^')) {
            self.advance();
            let e = self.unary();
            if self.failed() {
                self.leave();
                return 0.0;
            }
            base.powf(e)
        } else {
            base
        };
        self.leave();
        result
    }

    fn atom(&mut self) -> f64 {
        let tk = self.cur().clone();
        match tk {
            Tok::Number(v, _) => {
                self.advance();
                v
            }
            Tok::LParen => {
                self.advance();
                let v = self.expr();
                if self.failed() {
                    return 0.0;
                }
                if !matches!(self.cur(), Tok::RParen) {
                    self.fail(CalcErrKind::Incomplete, "missing ')'", "缺少右括号");
                    return 0.0;
                }
                self.advance();
                v
            }
            Tok::Ident(name) => {
                self.advance();
                if let Some(k) = lookup_const(&name) {
                    return k;
                }
                let Some((id, arity)) = lookup_func(&name) else {
                    // Unknown names are almost always file names (7-Zip, x86, C++).
                    self.fail(CalcErrKind::UnknownName, "unknown name", "未知名称");
                    return 0.0;
                };
                if !matches!(self.cur(), Tok::LParen) {
                    self.fail(
                        CalcErrKind::BadArity,
                        "function needs parentheses",
                        "函数后面要跟括号",
                    );
                    return 0.0;
                }
                self.advance(); // '('
                let a = self.expr();
                if self.failed() {
                    return 0.0;
                }
                let mut b = 0.0;
                let mut has_b = false;
                if matches!(self.cur(), Tok::Comma) {
                    self.advance();
                    has_b = true;
                    b = self.expr();
                    if self.failed() {
                        return 0.0;
                    }
                }
                if !matches!(self.cur(), Tok::RParen) {
                    self.fail(CalcErrKind::Incomplete, "missing ')'", "缺少右括号");
                    return 0.0;
                }
                self.advance();
                self.call_func(id, arity, a, b, has_b)
            }
            Tok::End => {
                self.fail(
                    CalcErrKind::Incomplete,
                    "incomplete expression",
                    "表达式不完整",
                );
                0.0
            }
            _ => {
                self.fail(
                    CalcErrKind::Unexpected,
                    "unexpected character",
                    "无法识别的符号",
                );
                0.0
            }
        }
    }

    fn call_func(&mut self, id: FnId, arity: u8, a: f64, b: f64, has_b: bool) -> f64 {
        if (arity == 2) != has_b {
            self.fail(
                CalcErrKind::BadArity,
                "wrong number of arguments",
                "参数个数不对",
            );
            return 0.0;
        }
        match id {
            FnId::Sqrt => {
                if a < 0.0 {
                    self.fail(
                        CalcErrKind::Domain,
                        "sqrt of negative number",
                        "sqrt 的参数不能为负",
                    );
                    return 0.0;
                }
                a.sqrt()
            }
            FnId::Abs => a.abs(),
            FnId::Sin => a.sin(),
            FnId::Cos => a.cos(),
            FnId::Tan => a.tan(),
            FnId::Asin => {
                if !(-1.0..=1.0).contains(&a) {
                    self.fail(
                        CalcErrKind::Domain,
                        "asin argument out of range",
                        "asin 的参数必须在 -1 到 1 之间",
                    );
                    return 0.0;
                }
                a.asin()
            }
            FnId::Acos => {
                if !(-1.0..=1.0).contains(&a) {
                    self.fail(
                        CalcErrKind::Domain,
                        "acos argument out of range",
                        "acos 的参数必须在 -1 到 1 之间",
                    );
                    return 0.0;
                }
                a.acos()
            }
            FnId::Atan => a.atan(),
            FnId::Sinh => a.sinh(),
            FnId::Cosh => a.cosh(),
            FnId::Tanh => a.tanh(),
            FnId::Ln => {
                if a <= 0.0 {
                    self.fail(
                        CalcErrKind::Domain,
                        "ln of non-positive number",
                        "ln 的参数必须大于 0",
                    );
                    return 0.0;
                }
                a.ln()
            }
            FnId::Log => {
                if a <= 0.0 {
                    self.fail(
                        CalcErrKind::Domain,
                        "log of non-positive number",
                        "log 的参数必须大于 0",
                    );
                    return 0.0;
                }
                a.log10()
            }
            FnId::Log2 => {
                if a <= 0.0 {
                    self.fail(
                        CalcErrKind::Domain,
                        "log2 of non-positive number",
                        "log2 的参数必须大于 0",
                    );
                    return 0.0;
                }
                a.log2()
            }
            FnId::Exp => a.exp(),
            FnId::Floor => a.floor(),
            FnId::Ceil => a.ceil(),
            FnId::Round => a.round(),
            FnId::Sign => {
                if a > 0.0 {
                    1.0
                } else if a < 0.0 {
                    -1.0
                } else {
                    0.0
                }
            }
            FnId::Pow => a.powf(b),
            FnId::Atan2 => a.atan2(b),
            FnId::Min => {
                if a < b {
                    a
                } else {
                    b
                }
            }
            FnId::Max => {
                if a > b {
                    a
                } else {
                    b
                }
            }
            FnId::Hypot => a.hypot(b),
        }
    }
}

/// Evaluate `text`. Returns [`CalcOutcome::NotExpression`] when the text should
/// be treated as a search term instead.
pub fn evaluate_calc(text: &str) -> CalcOutcome {
    if text.is_empty() {
        return CalcOutcome::NotExpression;
    }
    let toks = lex(text);
    if toks.iter().any(|t| matches!(t, Tok::Invalid)) {
        return CalcOutcome::NotExpression;
    }
    if !has_operator_or_call(&toks) {
        return CalcOutcome::NotExpression;
    }
    let mut parser = Parser::new(toks);
    match parser.parse() {
        Some(v) => CalcOutcome::Value(v),
        None => {
            let err = parser.err.unwrap_or(CalcError::new(
                CalcErrKind::Unexpected,
                "unexpected character",
                "无法识别的符号",
            ));
            if err.kind == CalcErrKind::UnknownName {
                return CalcOutcome::NotExpression;
            }
            CalcOutcome::Error(err)
        }
    }
}

/// Format integers without decimals; otherwise use C `%.12g` semantics.
pub fn format_calc_value(v: f64) -> String {
    if !v.is_finite() {
        return "nan".to_string();
    }
    let r = v.round_ties_even();
    if v.abs() < 1e15 && (v - r).abs() <= 1e-9 * 1.0_f64.max(v.abs()) {
        return format!("{r:.0}");
    }
    format_general(v, 12)
}

/// Minimal C `printf("%.<precision>g", v)` implementation for finite values.
fn format_general(v: f64, precision: usize) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    let p = precision.max(1);
    let sci = format!("{:.*e}", p - 1, v);
    let (mantissa, exp_str) = match sci.split_once('e') {
        Some((m, e)) => (m, e),
        None => return sci,
    };
    let exp: i32 = exp_str.parse().unwrap_or(0);

    let trimmed_mantissa = trim_fraction_zeros(mantissa);

    if exp < -4 || exp >= p as i32 {
        let sign = if exp < 0 { '-' } else { '+' };
        let digits = exp.unsigned_abs();
        if digits < 10 {
            format!("{trimmed_mantissa}e{sign}0{digits}")
        } else {
            format!("{trimmed_mantissa}e{sign}{digits}")
        }
    } else {
        let frac_digits = (p as i32 - 1 - exp).max(0) as usize;
        let fixed = format!("{v:.frac_digits$}");
        trim_fraction_zeros(&fixed)
    }
}

fn trim_fraction_zeros(s: &str) -> String {
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0');
        let trimmed = trimmed.strip_suffix('.').unwrap_or(trimmed);
        trimmed.to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(expr: &str) -> String {
        match evaluate_calc(expr) {
            CalcOutcome::Value(v) => format_calc_value(v),
            other => panic!("expected value for {expr:?}, got {other:?}"),
        }
    }

    fn err_kind(expr: &str) -> CalcErrKind {
        match evaluate_calc(expr) {
            CalcOutcome::Error(e) => e.kind,
            other => panic!("expected error for {expr:?}, got {other:?}"),
        }
    }

    #[test]
    fn exact_values_match_contract() {
        // Numeric expectations from the product specification and README examples.
        let cases: &[(&str, &str)] = &[
            ("2+3*4", "14"),
            ("(1+2)*3", "9"),
            ("2^3^2", "512"),
            ("sqrt(16)", "4"),
            ("10/4", "2.5"),
            ("1+2*3-4/2", "5"),
            ("-2^2", "-4"),
            ("10%3", "1"),
            ("log(100)", "2"),
            ("2(3+4)", "14"),
            ("1e3", "1000"),
            ("0.1+0.2", "0.3"),
            ("abs(-3)", "3"),
            ("floor(2.7)", "2"),
            ("ceil(2.1)", "3"),
            ("round(2.5)", "3"),
            ("round(-2.5)", "-3"),
            ("round(2.4)", "2"),
            ("min(3,5)", "3"),
            ("max(3,5)", "5"),
            ("pow(2,10)", "1024"),
            ("pi*2", "6.28318530718"),
            ("e^1", "2.71828182846"),
            ("sqrt(2)", "1.41421356237"),
            ("3-10", "-7"),
            ("100/4", "25"),
            ("1+2+3+4+5", "15"),
            ("sin(pi/2)", "1"),
            ("cos(0)", "1"),
            ("atan2(1,1)", "0.785398163397"),
            ("hypot(3,4)", "5"),
            ("sign(-7)", "-1"),
            ("sign(0)", "0"),
            ("log2(1024)", "10"),
            ("exp(1)", "2.71828182846"),
            ("2^10", "1024"),
            ("2*pi", "6.28318530718"),
            ("sqrt(16)+pi", "7.14159265359"),
            ("2.5E-2", "0.025"),
            (".5+.5", "1"),
            ("1.+1", "2"),
            ("2^-2", "0.25"),
            ("(-2)^2", "4"),
            ("2*-3", "-6"),
            ("-10%3", "-1"),
            ("asin(1)", "1.57079632679"),
            ("acos(1)", "0"),
            ("atan(1)", "0.785398163397"),
            ("sinh(0)", "0"),
            ("cosh(0)", "1"),
            ("tanh(0)", "0"),
            ("ln(e)", "1"),
            ("tan(0)", "0"),
            // Implicit multiplication also applies to constants: pi(2) = pi * 2.
            ("pi(2)", "6.28318530718"),
        ];
        for (expr, want) in cases {
            assert_eq!(&val(expr), want, "expr = {expr}");
        }
    }

    #[test]
    fn formatting_matches_c_percent_g() {
        assert_eq!(format_calc_value(1.0), "1");
        assert_eq!(format_calc_value(-0.0), "-0");
        assert_eq!(format_calc_value(25.0), "25");
        assert_eq!(format_calc_value(1e-5), "1e-05");
        assert_eq!(format_calc_value(1e-4), "0.0001");
        assert_eq!(format_calc_value(1e11), "100000000000");
        assert_eq!(format_calc_value(1e12), "1000000000000");
        assert_eq!(format_calc_value(1e15), "1e+15");
        assert_eq!(format_calc_value(1e16), "1e+16");
        assert_eq!(format_calc_value(123456789012345.0), "123456789012345");
        assert_eq!(format_calc_value(1.0 / 3.0), "0.333333333333");
        assert_eq!(format_calc_value(f64::NAN), "nan");
        assert_eq!(format_general(1234567890123.4, 12), "1.23456789012e+12");
        assert_eq!(format_general(9.9999999999995e-5, 12), "0.0001");
    }

    #[test]
    fn non_expressions_fall_back_to_search() {
        for expr in [
            "", "7-Zip", "pi", "e", "2", "3.14", "C++", "x86", "foo(1)", "-3", "+5", "2pi", "2e",
            "1.2.3", ".", "SQRT(16)", "2+3@", "notepad", "2 3+4@",
        ] {
            assert_eq!(
                evaluate_calc(expr),
                CalcOutcome::NotExpression,
                "expr = {expr:?}"
            );
        }
    }

    #[test]
    fn errors_have_expected_kinds_and_messages() {
        let cases: &[(&str, CalcErrKind, &str, &str)] = &[
            (
                "1/0",
                CalcErrKind::DivideByZero,
                "division by zero",
                "除数为零",
            ),
            ("10%0", CalcErrKind::ModByZero, "modulo by zero", "模数为零"),
            (
                "2+",
                CalcErrKind::Incomplete,
                "incomplete expression",
                "表达式不完整",
            ),
            ("2+(3", CalcErrKind::Incomplete, "missing ')'", "缺少右括号"),
            (
                "sqrt(16",
                CalcErrKind::Incomplete,
                "missing ')'",
                "缺少右括号",
            ),
            (
                "sqrt(-1)",
                CalcErrKind::Domain,
                "sqrt of negative number",
                "sqrt 的参数不能为负",
            ),
            (
                "ln(0)",
                CalcErrKind::Domain,
                "ln of non-positive number",
                "ln 的参数必须大于 0",
            ),
            (
                "log(0)",
                CalcErrKind::Domain,
                "log of non-positive number",
                "log 的参数必须大于 0",
            ),
            (
                "log2(0)",
                CalcErrKind::Domain,
                "log2 of non-positive number",
                "log2 的参数必须大于 0",
            ),
            (
                "asin(2)",
                CalcErrKind::Domain,
                "asin argument out of range",
                "asin 的参数必须在 -1 到 1 之间",
            ),
            (
                "acos(-2)",
                CalcErrKind::Domain,
                "acos argument out of range",
                "acos 的参数必须在 -1 到 1 之间",
            ),
            (
                "2+*3",
                CalcErrKind::Unexpected,
                "unexpected character",
                "无法识别的符号",
            ),
            (
                "2+3)",
                CalcErrKind::Unexpected,
                "unexpected trailing input",
                "末尾有多余内容",
            ),
            // "3(" is implicit multiplication, so the missing operand is reported as incomplete.
            (
                "2+3(",
                CalcErrKind::Incomplete,
                "incomplete expression",
                "表达式不完整",
            ),
            (
                "sin(1,2)",
                CalcErrKind::BadArity,
                "wrong number of arguments",
                "参数个数不对",
            ),
            (
                "pow(2)",
                CalcErrKind::BadArity,
                "wrong number of arguments",
                "参数个数不对",
            ),
            (
                "sqrt+1",
                CalcErrKind::BadArity,
                "function needs parentheses",
                "函数后面要跟括号",
            ),
            (
                "pow(0,-1)",
                CalcErrKind::Domain,
                "result is not a finite number",
                "结果不是有效数字",
            ),
        ];
        for (expr, kind, en, zh) in cases {
            match evaluate_calc(expr) {
                CalcOutcome::Error(e) => {
                    assert_eq!(e.kind, *kind, "expr = {expr}");
                    assert_eq!(e.en, *en, "expr = {expr}");
                    assert_eq!(e.zh, *zh, "expr = {expr}");
                }
                other => panic!("expected error for {expr:?}, got {other:?}"),
            }
        }
        assert_eq!(err_kind("1/0"), CalcErrKind::DivideByZero);
    }

    #[test]
    fn nested_input_does_not_overflow_stack() {
        let open = "(".repeat(400);
        let close = ")".repeat(400);
        let expr = format!("1+{open}2{close}");
        assert_eq!(err_kind(&expr), CalcErrKind::TooDeep);
        let expr = format!("1{}", "^".repeat(1000));
        assert!(matches!(evaluate_calc(&expr), CalcOutcome::Error(_)));
    }

    #[test]
    fn unknown_name_wins_when_it_is_the_first_failure() {
        assert_eq!(evaluate_calc("7-Zip"), CalcOutcome::NotExpression);
        assert_eq!(evaluate_calc("foo(1)+2"), CalcOutcome::NotExpression);
        assert_eq!(evaluate_calc("sqrt(1)+foo(2)"), CalcOutcome::NotExpression);
    }

    #[test]
    fn whitespace_is_ignored_but_detection_still_requires_operator() {
        assert_eq!(val("  2 + 3 * 4 "), "14");
        assert_eq!(evaluate_calc("  pi  "), CalcOutcome::NotExpression);
        assert_eq!(evaluate_calc(" 123 "), CalcOutcome::NotExpression);
    }
}
