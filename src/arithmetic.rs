//! Signed integer expressions for POSIX shell arithmetic expansion.

#[derive(Clone, Copy)]
enum Token<'a> {
    Number(i64),
    Float(f64),
    Name(&'a str),
    Op(&'a str),
    End,
}

fn token(source: &str) -> Result<(Token<'_>, &str), &'static str> {
    let source = source.trim_start();
    let Some(first) = source.bytes().next() else {
        return Ok((Token::End, source));
    };
    if first.is_ascii_alphanumeric() || first == b'_' {
        let end = source
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let (text, rest) = source.split_at(end);
        return if first.is_ascii_digit() {
            Ok((
                Token::Number(integer(text).ok_or("invalid integer constant")?),
                rest,
            ))
        } else {
            Ok((Token::Name(text), rest))
        };
    }
    for op in [
        "<<=", ">>=", "||", "&&", "==", "!=", "<=", ">=", "<<", ">>", "+=", "-=", "*=", "/=", "%=",
        "&=", "^=", "|=", "(", ")", "?", ":", ",", "=", "|", "^", "&", "<", ">", "+", "-", "*",
        "/", "%", "!", "~",
    ] {
        if let Some(rest) = source.strip_prefix(op) {
            return Ok((Token::Op(op), rest));
        }
    }
    Err("invalid arithmetic token")
}

fn based_digits(text: &str, radix: u32) -> Option<i64> {
    if !(2..=36).contains(&radix) {
        return None;
    }
    i64::from_str_radix(&text.replace('_', ""), radix).ok()
}

fn integer_extended(text: &str) -> Option<i64> {
    let (sign, text) = match text.as_bytes().first() {
        Some(b'+' | b'-') => (&text[..1], &text[1..]),
        _ => ("", text),
    };
    let (radix, digits) = if let Some((base, digits)) = text.split_once('#') {
        (base.replace('_', "").parse().ok()?, digits)
    } else if let Some(digits) = text.strip_prefix('[') {
        let (base, digits) = digits.split_once(']')?;
        (base.replace('_', "").parse().ok()?, digits)
    } else if let Some(digits) = text.strip_prefix("0b").or_else(|| text.strip_prefix("0B")) {
        (2, digits)
    } else if let Some(digits) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        (16, digits)
    } else {
        (10, text)
    };
    if sign.is_empty() {
        based_digits(digits, radix)
    } else {
        based_digits(&format!("{sign}{digits}"), radix)
    }
}

fn extended_token(source: &str) -> Result<(Token<'_>, &str), &'static str> {
    let source = source.trim_start();
    for op in ["**=", "&&=", "||=", "^^=", "**", "++", "--", "^^"] {
        if let Some(rest) = source.strip_prefix(op) {
            return Ok((Token::Op(op), rest));
        }
    }
    if let Some(close) = source.strip_prefix('[').and_then(|_| source.find(']')) {
        let start = close + 1;
        let end = start
            + source[start..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
        let number = integer_extended(&source[..end]).ok_or("invalid based integer")?;
        return Ok((Token::Number(number), &source[end..]));
    }
    if source
        .as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
    {
        let bytes = source.as_bytes();
        let digits = |start: usize| {
            start
                + bytes[start..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit() || **c == b'_')
                    .count()
        };
        let mut end = digits(0);
        if bytes.get(end) == Some(&b'#') {
            let start = end + 1;
            end = start
                + source[start..]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
            let number = integer_extended(&source[..end]).ok_or("invalid based integer")?;
            return Ok((Token::Number(number), &source[end..]));
        }
        let mut float = false;
        if bytes.get(end) == Some(&b'.') {
            float = true;
            end = digits(end + 1);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) && end != 0 {
            float = true;
            end += 1;
            if matches!(bytes.get(end), Some(b'+' | b'-')) {
                end += 1;
            }
            end = digits(end);
        }
        if float {
            let value = source[..end]
                .replace('_', "")
                .parse::<f64>()
                .map_err(|_| "invalid floating-point constant")?;
            return Ok((Token::Float(value), &source[end..]));
        }
    }
    if source.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        let end = source
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let number = integer_extended(&source[..end]).ok_or("invalid integer constant")?;
        return Ok((Token::Number(number), &source[end..]));
    }
    token(source)
}

fn integer(text: &str) -> Option<i64> {
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-' | b'+') => (&text[..1], &text[1..]),
        _ => ("", text),
    };
    let (radix, digits) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (16, hex)
    } else if digits.starts_with('0') {
        (8, digits)
    } else {
        (10, digits)
    };
    if sign.is_empty() {
        i64::from_str_radix(digits, radix).ok()
    } else {
        i64::from_str_radix(&format!("{sign}{digits}"), radix).ok()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Number {
    Integer(i64),
    Float(f64),
}

impl Number {
    const ZERO: Self = Self::Integer(0);

    pub(crate) fn is_zero(self) -> bool {
        match self {
            Self::Integer(n) => n == 0,
            Self::Float(n) => n == 0.0,
        }
    }

    pub(crate) fn integer(self) -> Result<i64, &'static str> {
        match self {
            Self::Integer(n) => Ok(n),
            Self::Float(_) => Err("expected an integer"),
        }
    }

    pub(crate) fn float(self) -> f64 {
        match self {
            Self::Integer(n) => n as f64,
            Self::Float(n) => n,
        }
    }
}

impl std::fmt::Display for Number {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Integer(n) => n.fmt(formatter),
            // Retain a decimal point when this value is read by a later let.
            Self::Float(n) => write!(formatter, "{n:?}"),
        }
    }
}

struct Value<'a> {
    number: Number,
    name: Option<&'a str>,
}

impl Value<'_> {
    fn number(number: Number) -> Self {
        Self { number, name: None }
    }
}

pub(crate) fn evaluate_mode(
    source: &str,
    extended: bool,
    variable: impl FnMut(&str, Option<Number>) -> Result<Option<String>, &'static str>,
) -> Result<Number, &'static str> {
    let mut parser = Parser {
        rest: source,
        extended,
        variable,
    };
    let value = parser.expression(0, true)?;
    if !matches!(parser.peek()?, Token::End) {
        return Err("unexpected arithmetic token");
    }
    parser.resolve(value, true)
}

// Disambiguation is syntax-only: e.g. division by zero must still be
// parsed as arithmetic, and probing an assignment must not mutate the shell.
pub(crate) fn cannot_parse(source: &str) -> bool {
    let mut parser = Parser {
        rest: source,
        extended: false,
        variable: |_: &str, _: Option<Number>| Ok(None),
    };
    match parser.expression(0, false) {
        Ok(_) => !matches!(parser.peek(), Ok(Token::End)),
        Err(error) => error != crate::stack::EXHAUSTED,
    }
}

// Only reject syntax that is already impossible before a whitespace
// boundary. An unfinished expression may still be completed by expansion.
pub(crate) fn cannot_parse_prefix(prefix: &str) -> bool {
    let Some(end) = prefix.rfind(|ch: char| ch.is_ascii_whitespace()) else {
        return false;
    };
    let mut parser = Parser {
        rest: &prefix[..end],
        extended: false,
        variable: |_: &str, _: Option<Number>| Ok(None),
    };
    match parser.expression(0, false) {
        Ok(_) => !matches!(parser.peek(), Ok(Token::End)),
        Err("invalid integer constant" | "invalid arithmetic token") => true,
        Err("expected arithmetic operand" | "missing arithmetic delimiter") => {
            !parser.rest.trim().is_empty()
        }
        Err(_) => false,
    }
}

// Between known boundaries, lexical errors and incompatible token pairs
// cannot be repaired by text from an opaque expansion.
pub(crate) fn rejects_bounded_literal(text: &str, at_end: bool) -> bool {
    let Some(start) = text.find(|ch: char| ch.is_ascii_whitespace()) else {
        return false;
    };
    let end = if at_end {
        text.len()
    } else {
        text.rfind(|ch: char| ch.is_ascii_whitespace()).unwrap()
    };
    let mut rest = &text[start..end];
    let mut previous_operand = false;
    let mut needs_operand = false;
    loop {
        let Ok((next, remainder)) = token(rest) else {
            return true;
        };
        match next {
            Token::End => return false,
            Token::Name(_) | Token::Number(_) | Token::Float(_) | Token::Op("(" | "!" | "~")
                if previous_operand =>
            {
                return true;
            }
            Token::Op(op) if needs_operand && !matches!(op, "(" | "+" | "-" | "!" | "~") => {
                return true;
            }
            Token::Name(_) | Token::Number(_) | Token::Float(_) | Token::Op(")") => {
                previous_operand = true;
                needs_operand = false;
            }
            Token::Op(_) => {
                previous_operand = false;
                needs_operand = true;
            }
        }
        rest = remainder;
    }
}

struct Parser<'a, F> {
    rest: &'a str,
    extended: bool,
    variable: F,
}

impl<'a, F: FnMut(&str, Option<Number>) -> Result<Option<String>, &'static str>> Parser<'a, F> {
    fn token(&self) -> Result<(Token<'a>, &'a str), &'static str> {
        if self.extended {
            extended_token(self.rest)
        } else {
            token(self.rest)
        }
    }

    fn peek(&self) -> Result<Token<'a>, &'static str> {
        Ok(self.token()?.0)
    }

    fn next(&mut self) -> Result<Token<'a>, &'static str> {
        let (token, rest) = self.token()?;
        self.rest = rest;
        Ok(token)
    }

    fn expect(&mut self, expected: &str) -> Result<(), &'static str> {
        match self.next()? {
            Token::Op(op) if op == expected => Ok(()),
            _ => Err("missing arithmetic delimiter"),
        }
    }

    fn resolve(&mut self, value: Value<'_>, active: bool) -> Result<Number, &'static str> {
        if !active {
            return Ok(Number::ZERO);
        }
        let Some(name) = value.name else {
            return Ok(value.number);
        };
        let Some(text) = (self.variable)(name, None)? else {
            return Ok(value.number);
        };
        let text = text.trim();
        if text.is_empty() {
            Ok(Number::ZERO)
        } else if let Some(value) = if self.extended {
            integer_extended(text)
        } else {
            integer(text)
        } {
            Ok(Number::Integer(value))
        } else if self.extended && (text.contains('.') || text.contains('e') || text.contains('E'))
        {
            match text.parse::<f64>() {
                Ok(value) => Ok(Number::Float(value)),
                Err(_) => Err("invalid arithmetic variable value"),
            }
        } else {
            Err(if self.extended {
                "invalid arithmetic variable value"
            } else {
                "arithmetic variable is not an integer"
            })
        }
    }

    fn increment(
        &mut self,
        value: Value<'a>,
        op: &str,
        postfix: bool,
        active: bool,
    ) -> Result<Value<'a>, &'static str> {
        let name = value
            .name
            .ok_or("increment or decrement requires a variable")?;
        let old = self.resolve(value, active)?;
        let new = numeric_binary(
            if op == "++" { "+" } else { "-" },
            old,
            Number::Integer(1),
            true,
        )?;
        if active {
            (self.variable)(name, Some(new))?;
        }
        Ok(Value::number(if postfix { old } else { new }))
    }

    fn expression(&mut self, minimum: u8, active: bool) -> Result<Value<'a>, &'static str> {
        if !crate::stack::available() {
            return Err(crate::stack::EXHAUSTED);
        }
        let mut left = match self.next()? {
            Token::Number(number) => Value::number(Number::Integer(number)),
            Token::Float(number) => Value::number(Number::Float(number)),
            Token::Name(name) => Value {
                number: Number::ZERO,
                name: Some(name),
            },
            Token::Op("(") => {
                let value = self.expression(0, active)?;
                self.expect(")")?;
                value
            }
            Token::Op(op @ ("++" | "--")) => {
                let operand = self.expression(14, active)?;
                self.increment(operand, op, false, active)?
            }
            Token::Op(op @ ("+" | "-" | "!" | "~")) => {
                let operand = self.expression(14, active)?;
                let number = self.resolve(operand, active)?;
                Value::number(match op {
                    "+" => number,
                    "-" => match number {
                        Number::Integer(n) => Number::Integer(n.wrapping_neg()),
                        Number::Float(n) => Number::Float(-n),
                    },
                    "!" => Number::Integer(i64::from(number.is_zero())),
                    _ => Number::Integer(!number.integer()?),
                })
            }
            _ => return Err("expected arithmetic operand"),
        };
        while let Token::Op(op) = self.peek()? {
            if matches!(op, "++" | "--") && minimum <= 14 {
                self.next()?;
                left = self.increment(left, op, true, active)?;
                continue;
            }
            let power = match op {
                "," => 0,
                "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "<<=" | ">>=" | "&=" | "^=" | "|="
                | "**=" | "&&=" | "||=" | "^^=" => 1,
                "?" => 2,
                "||" | "^^" => 3,
                "&&" => 4,
                "|" => 5,
                "^" => 6,
                "&" => 7,
                "==" | "!=" => 8,
                "<" | "<=" | ">" | ">=" => 9,
                "<<" | ">>" => 10,
                "+" | "-" => 11,
                "*" | "/" | "%" => 12,
                "**" => 13,
                _ => break,
            };
            let power = if self.extended {
                match op {
                    "<<" | ">>" => 13,
                    "&" => 12,
                    "^" => 11,
                    "|" => 10,
                    "**" => 9,
                    "*" | "/" | "%" => 8,
                    "+" | "-" => 7,
                    "<" | "<=" | ">" | ">=" => 6,
                    "==" | "!=" => 5,
                    _ => power,
                }
            } else {
                power
            };
            if power < minimum {
                break;
            }
            self.next()?;
            let name = if power == 1 {
                Some(
                    left.name
                        .ok_or("arithmetic assignment requires a variable")?,
                )
            } else {
                None
            };
            let lhs = if op == "=" {
                Number::ZERO
            } else {
                self.resolve(left, active)?
            };
            if op == "?" {
                let yes = self.expression(0, active && !lhs.is_zero())?;
                let yes = self.resolve(yes, active && !lhs.is_zero())?;
                self.expect(":")?;
                let no = self.expression(2, active && lhs.is_zero())?;
                let no = self.resolve(no, active && lhs.is_zero())?;
                left = Value::number(if !lhs.is_zero() { yes } else { no });
                continue;
            }
            let rhs_active = active
                && !(matches!(op, "&&" | "&&=") && lhs.is_zero()
                    || matches!(op, "||" | "||=") && !lhs.is_zero());
            let right = self.expression(power + u8::from(power != 1 && op != "**"), rhs_active)?;
            let rhs = self.resolve(right, rhs_active)?;
            let result = if !active {
                Number::ZERO
            } else if op == "=" {
                rhs
            } else {
                numeric_binary(
                    if power == 1 { &op[..op.len() - 1] } else { op },
                    lhs,
                    rhs,
                    self.extended,
                )?
            };
            if let Some(name) = name.filter(|_| active) {
                (self.variable)(name, Some(result))?;
            }
            left = Value::number(result);
        }
        Ok(left)
    }
}

fn numeric_binary(
    op: &str,
    lhs: Number,
    rhs: Number,
    extended: bool,
) -> Result<Number, &'static str> {
    if op == "," {
        return Ok(rhs);
    }
    if let (Number::Integer(a), Number::Integer(b)) = (lhs, rhs) {
        if !(extended && op == "**" && b < 0) {
            return binary(op, a, b).map(Number::Integer);
        }
    }
    let (a, b) = (lhs.float(), rhs.float());
    Ok(match op {
        "+" => Number::Float(a + b),
        "-" => Number::Float(a - b),
        "*" => Number::Float(a * b),
        "/" if b != 0.0 => Number::Float(a / b),
        "/" => return Err("invalid arithmetic division"),
        "**" => Number::Float(a.powf(b)),
        "&&" => Number::Integer(i64::from(a != 0.0 && b != 0.0)),
        "||" => Number::Integer(i64::from(a != 0.0 || b != 0.0)),
        "^^" => Number::Integer(i64::from((a != 0.0) ^ (b != 0.0))),
        "==" => Number::Integer(i64::from(a == b)),
        "!=" => Number::Integer(i64::from(a != b)),
        "<" => Number::Integer(i64::from(a < b)),
        "<=" => Number::Integer(i64::from(a <= b)),
        ">" => Number::Integer(i64::from(a > b)),
        ">=" => Number::Integer(i64::from(a >= b)),
        _ => return Err("operator requires integers"),
    })
}

fn binary(op: &str, lhs: i64, rhs: i64) -> Result<i64, &'static str> {
    Ok(match op {
        "," => rhs,
        "+" => lhs.wrapping_add(rhs),
        "-" => lhs.wrapping_sub(rhs),
        "*" => lhs.wrapping_mul(rhs),
        "**" => {
            let mut exponent = u64::try_from(rhs).map_err(|_| "negative integer exponent")?;
            let (mut value, mut base) = (1_i64, lhs);
            while exponent != 0 {
                if exponent & 1 != 0 {
                    value = value.wrapping_mul(base);
                }
                base = base.wrapping_mul(base);
                exponent >>= 1;
            }
            value
        }
        "/" => lhs.checked_div(rhs).ok_or("invalid arithmetic division")?,
        "%" => lhs.checked_rem(rhs).ok_or("invalid arithmetic remainder")?,
        "<<" | ">>" => {
            let shift = u32::try_from(rhs)
                .ok()
                .filter(|&value| value < i64::BITS)
                .ok_or("invalid shift count")?;
            if op == "<<" {
                lhs << shift
            } else {
                lhs >> shift
            }
        }
        "&" => lhs & rhs,
        "|" => lhs | rhs,
        "^" => lhs ^ rhs,
        "&&" => i64::from(lhs != 0 && rhs != 0),
        "||" => i64::from(lhs != 0 || rhs != 0),
        "^^" => i64::from((lhs != 0) ^ (rhs != 0)),
        "==" => i64::from(lhs == rhs),
        "!=" => i64::from(lhs != rhs),
        "<" => i64::from(lhs < rhs),
        "<=" => i64::from(lhs <= rhs),
        ">" => i64::from(lhs > rhs),
        ">=" => i64::from(lhs >= rhs),
        _ => unreachable!("unknown arithmetic operator"),
    })
}
