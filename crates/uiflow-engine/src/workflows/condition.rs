//! Small, safe predicate language for workflow rule `when` expressions.
//!
//! Grammar:
//! ```text
//! expr       := or
//! or         := and ("||" and)*
//! and        := unary ("&&" unary)*
//! unary      := "!" unary | primary
//! primary    := "(" expr ")" | comparison
//! comparison := operand (op operand)?
//! op         := "==" | "!=" | ">=" | "<=" | ">" | "<" | "contains" | "starts_with"
//!             | "ends_with" | "in"
//! operand    := event_path | "{{event.path}}" | string | number | true | false
//!             | null | "[" literal ("," literal)* "]"
//! ```
//! There are no function calls, shell escapes, environment lookups, or variables
//! beyond read-only `event.*` fields. Missing payload paths evaluate to `null`.

use std::cmp::Ordering;

use serde_json::Value;
use uiflow_core::{CoreError, CoreResult, Event};

use super::interpolate::{normalize_event_path, resolve_event_value, severity_from_str};

const MAX_CONDITION_LEN: usize = 4_096;
const MAX_DEPTH: usize = 32;

/// A parsed, validated rule condition.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    expr: Expr,
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Compare {
        left: Operand,
        op: CompareOp,
        right: Operand,
    },
    Truthy(Operand),
}

#[derive(Debug, Clone, PartialEq)]
enum Operand {
    Path(String),
    Literal(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompareOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Contains,
    StartsWith,
    EndsWith,
    In,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    And,
    Or,
    Not,
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Ident(String),
    Str(String),
    Number(f64),
}

impl Condition {
    /// Parse and validate a condition expression.
    pub fn parse(input: &str) -> CoreResult<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(CoreError::Validation(
                "condition expression must not be empty".into(),
            ));
        }
        if trimmed.len() > MAX_CONDITION_LEN {
            return Err(CoreError::Validation(format!(
                "condition expression is too long ({} bytes, maximum {MAX_CONDITION_LEN})",
                trimmed.len()
            )));
        }
        let tokens = lex(trimmed)?;
        let mut parser = Parser { tokens, pos: 0 };
        let expr = parser.parse_expr(0)?;
        if parser.pos != parser.tokens.len() {
            return Err(CoreError::Validation(
                "unexpected trailing tokens in condition expression".into(),
            ));
        }
        Ok(Self { expr })
    }

    /// Evaluate the condition against an event. Never panics and never performs I/O.
    pub fn evaluate(&self, event: &Event) -> bool {
        evaluate_expr(&self.expr, event)
    }
}

/// Evaluate an optional `when` expression (`None` and blank strings are `true`).
pub fn evaluate_when(when: Option<&str>, event: &Event) -> CoreResult<bool> {
    match when {
        None => Ok(true),
        Some(expr) if expr.trim().is_empty() => Ok(true),
        Some(expr) => Ok(Condition::parse(expr)?.evaluate(event)),
    }
}

fn lex(input: &str) -> CoreResult<Vec<Token>> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if byte.is_ascii_whitespace() {
            pos += 1;
            continue;
        }
        let start = pos;
        match byte {
            b'(' => {
                tokens.push(Token::LParen);
                pos += 1;
            }
            b')' => {
                tokens.push(Token::RParen);
                pos += 1;
            }
            b'[' => {
                tokens.push(Token::LBracket);
                pos += 1;
            }
            b']' => {
                tokens.push(Token::RBracket);
                pos += 1;
            }
            b',' => {
                tokens.push(Token::Comma);
                pos += 1;
            }
            b'&' if pos + 1 < bytes.len() && bytes[pos + 1] == b'&' => {
                tokens.push(Token::And);
                pos += 2;
            }
            b'|' if pos + 1 < bytes.len() && bytes[pos + 1] == b'|' => {
                tokens.push(Token::Or);
                pos += 2;
            }
            b'=' if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' => {
                tokens.push(Token::Eq);
                pos += 2;
            }
            b'!' if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' => {
                tokens.push(Token::Ne);
                pos += 2;
            }
            b'!' => {
                tokens.push(Token::Not);
                pos += 1;
            }
            b'>' if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' => {
                tokens.push(Token::Ge);
                pos += 2;
            }
            b'>' => {
                tokens.push(Token::Gt);
                pos += 1;
            }
            b'<' if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' => {
                tokens.push(Token::Le);
                pos += 2;
            }
            b'<' => {
                tokens.push(Token::Lt);
                pos += 1;
            }
            b'"' => {
                let mut out = String::new();
                pos += 1;
                let mut closed = false;
                while pos < bytes.len() {
                    let ch = input[pos..].chars().next().ok_or_else(|| {
                        CoreError::Validation("invalid character in condition string".into())
                    })?;
                    pos += ch.len_utf8();
                    match ch {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => {
                            let escaped = input[pos..].chars().next().ok_or_else(|| {
                                CoreError::Validation(
                                    "unterminated escape in condition string".into(),
                                )
                            })?;
                            pos += escaped.len_utf8();
                            match escaped {
                                'n' => out.push('\n'),
                                'r' => out.push('\r'),
                                't' => out.push('\t'),
                                '"' => out.push('"'),
                                '\\' => out.push('\\'),
                                other => {
                                    out.push('\\');
                                    out.push(other);
                                }
                            }
                        }
                        other => out.push(other),
                    }
                }
                if !closed {
                    return Err(CoreError::Validation(
                        "unterminated string literal in condition expression".into(),
                    ));
                }
                tokens.push(Token::Str(out));
            }
            b'{' if pos + 1 < bytes.len() && bytes[pos + 1] == b'{' => {
                let rest = &input[pos + 2..];
                let Some(close) = rest.find("}}") else {
                    return Err(CoreError::Validation(
                        "unterminated '{{' placeholder in condition expression".into(),
                    ));
                };
                let normalized = normalize_event_path(&rest[..close])?;
                tokens.push(Token::Ident(normalized));
                pos = pos + 2 + close + 2;
            }
            b'-' | b'0'..=b'9' => {
                if byte == b'-' && !(pos + 1 < bytes.len() && bytes[pos + 1].is_ascii_digit()) {
                    return Err(CoreError::Validation(format!(
                        "unexpected '-' at byte {pos} in condition expression"
                    )));
                }
                let mut end = pos + 1;
                while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                    end += 1;
                }
                let text = &input[start..end];
                let number: f64 = text.parse().map_err(|_| {
                    CoreError::Validation(format!(
                        "invalid number '{text}' in condition expression"
                    ))
                })?;
                tokens.push(Token::Number(number));
                pos = end;
            }
            _ if byte.is_ascii_alphabetic() || byte == b'_' => {
                let mut end = pos + 1;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric()
                        || matches!(bytes[end], b'_' | b'-' | b'.'))
                {
                    end += 1;
                }
                tokens.push(Token::Ident(input[start..end].to_string()));
                pos = end;
            }
            _ => {
                let ch = input[pos..].chars().next().unwrap_or('?');
                return Err(CoreError::Validation(format!(
                    "unexpected character '{ch}' at byte {pos} in condition expression"
                )));
            }
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn check_depth(depth: usize) -> CoreResult<()> {
        if depth > MAX_DEPTH {
            Err(CoreError::Validation(
                "condition expression is nested too deeply".into(),
            ))
        } else {
            Ok(())
        }
    }

    fn parse_expr(&mut self, depth: usize) -> CoreResult<Expr> {
        Self::check_depth(depth)?;
        self.parse_or(depth)
    }

    fn parse_or(&mut self, depth: usize) -> CoreResult<Expr> {
        let mut left = self.parse_and(depth)?;
        while matches!(self.peek(), Some(Token::Or)) {
            self.pos += 1;
            let right = self.parse_and(depth + 1)?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self, depth: usize) -> CoreResult<Expr> {
        let mut left = self.parse_unary(depth)?;
        while matches!(self.peek(), Some(Token::And)) {
            self.pos += 1;
            let right = self.parse_unary(depth + 1)?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_unary(&mut self, depth: usize) -> CoreResult<Expr> {
        Self::check_depth(depth)?;
        if matches!(self.peek(), Some(Token::Not)) {
            self.pos += 1;
            let inner = self.parse_unary(depth + 1)?;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.parse_primary(depth)
    }

    fn parse_primary(&mut self, depth: usize) -> CoreResult<Expr> {
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            let inner = self.parse_expr(depth + 1)?;
            return match self.advance() {
                Some(Token::RParen) => Ok(inner),
                _ => Err(CoreError::Validation(
                    "expected ')' in condition expression".into(),
                )),
            };
        }
        let left = self.parse_operand(depth)?;
        let op = match self.peek() {
            Some(Token::Eq) => Some(CompareOp::Eq),
            Some(Token::Ne) => Some(CompareOp::Ne),
            Some(Token::Gt) => Some(CompareOp::Gt),
            Some(Token::Ge) => Some(CompareOp::Ge),
            Some(Token::Lt) => Some(CompareOp::Lt),
            Some(Token::Le) => Some(CompareOp::Le),
            Some(Token::Ident(word)) => match word.as_str() {
                "contains" => Some(CompareOp::Contains),
                "starts_with" => Some(CompareOp::StartsWith),
                "ends_with" => Some(CompareOp::EndsWith),
                "in" => Some(CompareOp::In),
                _ => None,
            },
            _ => None,
        };
        if let Some(op) = op {
            self.pos += 1;
            let right = self.parse_operand(depth + 1)?;
            Ok(Expr::Compare { left, op, right })
        } else {
            Ok(Expr::Truthy(left))
        }
    }

    fn parse_operand(&mut self, depth: usize) -> CoreResult<Operand> {
        Self::check_depth(depth)?;
        match self.advance() {
            Some(Token::Str(text)) => Ok(Operand::Literal(Value::String(text))),
            Some(Token::Number(number)) => serde_json::Number::from_f64(number)
                .map(|n| Operand::Literal(Value::Number(n)))
                .ok_or_else(|| {
                    CoreError::Validation("invalid number in condition expression".into())
                }),
            Some(Token::LBracket) => {
                let mut items = Vec::new();
                if matches!(self.peek(), Some(Token::RBracket)) {
                    self.pos += 1;
                    return Ok(Operand::Literal(Value::Array(items)));
                }
                loop {
                    match self.parse_operand(depth + 1)? {
                        Operand::Literal(value) => items.push(value),
                        Operand::Path(_) => {
                            return Err(CoreError::Validation(
                                "list literals in conditions may only contain literal values"
                                    .into(),
                            ))
                        }
                    }
                    match self.advance() {
                        Some(Token::Comma) => continue,
                        Some(Token::RBracket) => break,
                        _ => {
                            return Err(CoreError::Validation(
                                "expected ',' or ']' in list literal".into(),
                            ))
                        }
                    }
                }
                Ok(Operand::Literal(Value::Array(items)))
            }
            Some(Token::Ident(word)) => match word.as_str() {
                "true" => Ok(Operand::Literal(Value::Bool(true))),
                "false" => Ok(Operand::Literal(Value::Bool(false))),
                "null" => Ok(Operand::Literal(Value::Null)),
                other if other.starts_with("event.") => {
                    Ok(Operand::Path(normalize_event_path(other)?))
                }
                other => Err(CoreError::Validation(format!(
                    "unknown identifier '{other}' in condition expression (use event.* placeholders or quoted strings)"
                ))),
            },
            Some(other) => Err(CoreError::Validation(format!(
                "unexpected token {other:?} in condition expression"
            ))),
            None => Err(CoreError::Validation(
                "unexpected end of condition expression".into(),
            )),
        }
    }
}

fn evaluate_expr(expr: &Expr, event: &Event) -> bool {
    match expr {
        Expr::Or(left, right) => evaluate_expr(left, event) || evaluate_expr(right, event),
        Expr::And(left, right) => evaluate_expr(left, event) && evaluate_expr(right, event),
        Expr::Not(inner) => !evaluate_expr(inner, event),
        Expr::Truthy(operand) => truthy(&resolve_operand(operand, event).0),
        Expr::Compare { left, op, right } => {
            let (left_value, left_is_severity) = resolve_operand(left, event);
            let (right_value, right_is_severity) = resolve_operand(right, event);
            compare(
                &left_value,
                *op,
                &right_value,
                left_is_severity || right_is_severity,
            )
        }
    }
}

fn resolve_operand(operand: &Operand, event: &Event) -> (Value, bool) {
    match operand {
        Operand::Literal(value) => (value.clone(), false),
        Operand::Path(path) => {
            let segments: Vec<String> = path.split('.').skip(1).map(str::to_string).collect();
            let is_severity = path == "event.severity";
            (
                resolve_event_value(event, &segments).unwrap_or(Value::Null),
                is_severity,
            )
        }
    }
}

fn compare(left: &Value, op: CompareOp, right: &Value, severity_hint: bool) -> bool {
    match op {
        CompareOp::Eq => values_equal(left, right),
        CompareOp::Ne => !values_equal(left, right),
        CompareOp::Gt | CompareOp::Ge | CompareOp::Lt | CompareOp::Le => {
            match order_values(left, right, severity_hint) {
                Some(ordering) => match op {
                    CompareOp::Gt => ordering == Ordering::Greater,
                    CompareOp::Ge => ordering != Ordering::Less,
                    CompareOp::Lt => ordering == Ordering::Less,
                    CompareOp::Le => ordering != Ordering::Greater,
                    _ => false,
                },
                None => false,
            }
        }
        CompareOp::Contains => match (left, right) {
            (Value::String(haystack), Value::String(needle)) => haystack.contains(needle),
            (Value::Array(items), needle) => items.iter().any(|item| values_equal(item, needle)),
            (Value::Object(map), Value::String(key)) => map.contains_key(key),
            _ => false,
        },
        CompareOp::StartsWith => {
            matches!((left, right), (Value::String(a), Value::String(b)) if a.starts_with(b))
        }
        CompareOp::EndsWith => {
            matches!((left, right), (Value::String(a), Value::String(b)) if a.ends_with(b))
        }
        CompareOp::In => match right {
            Value::Array(items) => items.iter().any(|item| values_equal(left, item)),
            Value::String(haystack) => {
                matches!(left, Value::String(needle) if haystack.contains(needle))
            }
            Value::Object(map) => matches!(left, Value::String(key) if map.contains_key(key)),
            _ => false,
        },
    }
}

fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        _ => left == right,
    }
}

fn order_values(left: &Value, right: &Value, severity_hint: bool) -> Option<Ordering> {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a.as_f64()?.partial_cmp(&b.as_f64()?),
        (Value::String(a), Value::String(b)) => {
            if severity_hint {
                if let (Some(left_sev), Some(right_sev)) =
                    (severity_from_str(a), severity_from_str(b))
                {
                    return Some(left_sev.cmp(&right_sev));
                }
            }
            Some(a.cmp(b))
        }
        _ => None,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uiflow_core::EventSeverity;

    fn event() -> Event {
        Event {
            id: "evt-1".into(),
            kind: "build.failed".into(),
            source: "cargo".into(),
            severity: EventSeverity::Error,
            timestamp_rfc3339: "2026-12-25T16:02:00Z".into(),
            payload: json!({
                "exit_code": 101,
                "crate": "uiflow-app",
                "message": "error[E0308]: mismatched types",
                "tags": ["ci", "release"],
                "retry": false
            }),
        }
    }

    fn eval(expr: &str) -> bool {
        Condition::parse(expr)
            .expect("valid condition")
            .evaluate(&event())
    }

    #[test]
    fn evaluates_comparisons_and_paths() {
        assert!(eval("event.kind == \"build.failed\""));
        assert!(eval("{{event.payload.exit_code}} != 0"));
        assert!(eval("event.payload.exit_code >= 100"));
        assert!(!eval("event.payload.exit_code < 100"));
        assert!(eval(
            "event.source == \"cargo\" && event.kind == \"build.failed\""
        ));
        assert!(eval("event.payload.retry == false"));
        assert!(eval("event.payload.missing == null"));
    }

    #[test]
    fn evaluates_severity_ordering_semantically() {
        assert!(eval("event.severity >= \"warn\""));
        assert!(eval("event.severity >= \"error\""));
        assert!(!eval("event.severity > \"critical\""));
        assert!(eval("event.severity == \"error\""));
        assert!(!eval("event.severity < \"info\""));
    }

    #[test]
    fn evaluates_string_and_list_operators() {
        assert!(eval("event.payload.message contains \"E0308\""));
        assert!(eval("event.payload.message starts_with \"error\""));
        assert!(eval("event.payload.message ends_with \"types\""));
        assert!(eval("event.source in [\"cargo\", \"npm\"]"));
        assert!(!eval("event.source in [\"npm\"]"));
        assert!(eval("\"ci\" in event.payload.tags"));
        assert!(eval("event.kind contains \"build\""));
        assert!(eval("!event.payload.retry"));
    }

    #[test]
    fn parentheses_and_precedence_work() {
        assert!(eval(
            "(event.kind == \"x\" || event.kind == \"build.failed\") && event.source == \"cargo\""
        ));
        assert!(eval(
            "event.kind == \"x\" || event.kind == \"build.failed\" && event.source == \"cargo\""
        ));
        assert!(!eval("(event.kind == \"x\" || event.kind == \"y\")"));
    }

    #[test]
    fn rejects_unsafe_or_malformed_expressions() {
        assert!(Condition::parse("").is_err());
        assert!(Condition::parse("event.kind ==").is_err());
        assert!(Condition::parse("env.PATH == \"/usr/bin\"").is_err());
        assert!(Condition::parse("event.kind == \"a\" ; rm -rf /").is_err());
        assert!(Condition::parse("system(\"id\") == 1").is_err());
        assert!(Condition::parse("(event.kind == \"a\"").is_err());
        assert!(Condition::parse("event.kind == \"unterminated").is_err());
        assert!(Condition::parse(&format!("{}true", "!".repeat(40))).is_err());
        assert!(Condition::parse("event.payload.tags == [event.kind]").is_err());
        assert!(evaluate_when(None, &event()).expect("none"));
        assert!(evaluate_when(Some("   "), &event()).expect("blank"));
    }
}
