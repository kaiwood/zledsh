use std::ffi::{CString, OsString};

unsafe extern "C" {
    fn zledsh_character_number(
        input: *const libc::c_char,
        len: usize,
        number: *mut libc::c_uint,
    ) -> usize;
    fn zledsh_parse_double(input: *const libc::c_char, value: *mut libc::c_double) -> libc::c_int;
}
use std::os::unix::ffi::OsStrExt;

use super::Invocation;
use super::descriptors::Descriptors;

impl Invocation<'_> {
    pub(super) fn output_builtin(&self, name: &str, args: &[OsString], fds: &Descriptors) -> u8 {
        let mut bytes = Vec::new();
        let mut bad_operand = false;
        let mut emit = |bytes: &mut Vec<u8>| {
            if !bytes.is_empty() {
                fds[1]
                    .write_bytes(bytes)
                    .map_err(|error| error.to_string())?;
                bytes.clear();
            }
            Ok(())
        };
        let result = if name == "echo" {
            echo(args, &mut bytes);
            Ok(())
        } else {
            printf(self, args, &mut bytes, &mut emit, |operand| {
                bad_operand = true;
                self.report_utility(
                    &fds[2],
                    name,
                    &format!("invalid numeric operand: {}", super::quote_scalar(operand)),
                );
            })
        };
        if let Err(error) = emit(&mut bytes).and(result) {
            self.report_utility(&fds[2], name, &error);
            return 1;
        }
        u8::from(bad_operand)
    }
}

fn echo(args: &[OsString], output: &mut Vec<u8>) {
    // Use the XSI operand rules: no options, and interpret backslash escapes.
    for (index, arg) in args.iter().enumerate() {
        if index != 0 {
            output.push(b' ');
        }
        let mut arg = arg.as_bytes();
        while !arg.is_empty() {
            if escape(&mut arg, output, true) {
                return;
            }
        }
    }
    output.push(b'\n');
}

// Consume a byte or a backslash escape. In operands (echo and %b),
// octal escapes start with zero and \c stops the whole utility.
fn escape(input: &mut &[u8], output: &mut Vec<u8>, operand: bool) -> bool {
    let byte = input[0];
    *input = &input[1..];
    if byte != b'\\' || input.is_empty() {
        output.push(byte);
        return false;
    }
    let next = input[0];
    let byte = match next {
        b'\\' => b'\\',
        b'a' => 7,
        b'b' => 8,
        b'f' => 12,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'v' => 11,
        b'c' if operand => return true,
        b'0'..=b'7' if !operand || next == b'0' => {
            if operand {
                *input = &input[1..];
            }
            let mut value = 0u8;
            for _ in 0..3 {
                if let [digit @ b'0'..=b'7', rest @ ..] = *input {
                    value = value.wrapping_mul(8).wrapping_add(digit - b'0');
                    *input = rest;
                } else {
                    break;
                }
            }
            output.push(value);
            return false;
        }
        _ => {
            output.push(b'\\');
            return false;
        }
    };
    output.push(byte);
    *input = &input[1..];
    false
}

#[derive(Default)]
struct Conversion {
    position: Option<usize>,
    flags: Flags,
    width: usize,
    precision: Option<usize>,
    kind: u8,
}

#[derive(Default)]
struct Flags {
    left: bool,
    plus: bool,
    space: bool,
    alternate: bool,
    zero: bool,
}

fn digits(input: &mut &[u8]) -> Result<Option<usize>, String> {
    let end = input
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let (digits, rest) = input.split_at(end);
    *input = rest;
    if digits.is_empty() {
        return Ok(None);
    }
    let value = std::str::from_utf8(digits)
        .unwrap()
        .parse::<usize>()
        .map_err(|_| "format number out of range")?;
    if value > 1_000_000 {
        return Err("format number out of range".into());
    }
    Ok(Some(value))
}

fn conversion(input: &mut &[u8]) -> Result<Conversion, String> {
    let mut spec = Conversion::default();
    let mut candidate = *input;
    if let Some(position) = digits(&mut candidate)?
        && let [b'$', rest @ ..] = candidate
    {
        spec.position = position.checked_sub(1);
        if spec.position.is_none() {
            return Err("numbered conversion starts at 1".into());
        }
        *input = rest;
    }
    while let [flag, rest @ ..] = *input {
        match flag {
            b'-' => spec.flags.left = true,
            b'+' => spec.flags.plus = true,
            b' ' => spec.flags.space = true,
            b'#' => spec.flags.alternate = true,
            b'0' => spec.flags.zero = true,
            _ => break,
        }
        *input = rest;
    }
    spec.width = digits(input)?.unwrap_or(0);
    if let [b'.', rest @ ..] = *input {
        *input = rest;
        spec.precision = Some(digits(input)?.unwrap_or(0));
    }
    let Some((&kind, rest)) = input.split_first() else {
        return Err("incomplete conversion".into());
    };
    if !b"bcsdiouxXaAeEfFgG".contains(&kind) {
        return Err(format!("unsupported conversion: %{}", char::from(kind)));
    }
    spec.kind = kind;
    *input = rest;
    Ok(spec)
}

fn printf(
    shell: &Invocation<'_>,
    args: &[OsString],
    output: &mut Vec<u8>,
    emit: &mut impl FnMut(&mut Vec<u8>) -> Result<(), String>,
    mut bad_operand: impl FnMut(&[u8]),
) -> Result<(), String> {
    let args = if args.first().is_some_and(|arg| arg == "--") {
        &args[1..]
    } else {
        args
    };
    let (format, mut args) = args.split_first().ok_or("missing format operand")?;
    loop {
        let mut format = format.as_bytes();
        let mut consumed = 0;
        let mut mode = None;
        while !format.is_empty() {
            match format {
                [b'%', b'%', rest @ ..] => {
                    output.push(b'%');
                    format = rest;
                }
                [b'%', rest @ ..] => {
                    format = rest;
                    let spec = conversion(&mut format)?;
                    let numbered = spec.position.is_some();
                    if mode
                        .replace(numbered)
                        .is_some_and(|previous| previous != numbered)
                    {
                        return Err("cannot mix numbered and unnumbered conversions".into());
                    }
                    let index = spec.position.unwrap_or(consumed);
                    consumed = consumed.max(index + 1);
                    if numbered && index >= args.len() {
                        return Err(format!("missing operand {}", index + 1));
                    }
                    if spec.write(
                        shell,
                        args.get(index).map(|arg| arg.as_bytes()),
                        output,
                        &mut bad_operand,
                    )? {
                        return Ok(());
                    }
                }
                _ => {
                    escape(&mut format, output, false);
                }
            }
            if output.len() >= 65_536 {
                emit(output)?;
            }
        }
        if consumed == 0 || consumed >= args.len() {
            return Ok(());
        }
        args = &args[consumed..];
    }
}

impl Conversion {
    fn write(
        &self,
        shell: &Invocation<'_>,
        supplied: Option<&[u8]>,
        output: &mut Vec<u8>,
        bad_operand: &mut impl FnMut(&[u8]),
    ) -> Result<bool, String> {
        let operand = supplied.unwrap_or_default();
        match self.kind {
            b's' => self.text(operand, output),
            b'c' => self.pad(b"", &operand[..operand.len().min(1)], 0, output),
            b'b' => {
                let mut input = operand;
                let mut buffer = Vec::new();
                while !input.is_empty() {
                    if escape(&mut input, &mut buffer, true) {
                        self.text(&buffer, output);
                        return Ok(true);
                    }
                }
                self.text(&buffer, output);
            }
            b'a' | b'A' | b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                let locale = crate::locale::Locale::category(
                    libc::LC_NUMERIC_MASK,
                    &shell.locale_setting("LC_NUMERIC"),
                );
                let mut format = || self.float(supplied, output, bad_operand);
                return if let Some(locale) = locale {
                    locale.with(format)
                } else {
                    format()
                };
            }
            kind => {
                let signed = matches!(kind, b'd' | b'i');
                let (number, negative, valid) = parse_number(shell, operand, signed);
                if supplied.is_some() && !valid {
                    bad_operand(operand);
                }
                let mut digits = match kind {
                    b'o' => format!("{number:o}"),
                    b'x' => format!("{number:x}"),
                    b'X' => format!("{number:X}"),
                    _ => number.to_string(),
                };
                if number == 0 && self.precision == Some(0) {
                    digits.clear();
                }
                let prefix = match kind {
                    _ if signed && negative => b"-".as_slice(),
                    _ if signed && self.flags.plus => b"+",
                    _ if signed && self.flags.space => b" ",
                    b'x' if self.flags.alternate && number != 0 => b"0x",
                    b'X' if self.flags.alternate && number != 0 => b"0X",
                    _ => b"",
                };
                let mut zeros = self.precision.unwrap_or(0).saturating_sub(digits.len());
                if kind == b'o' && self.flags.alternate && !digits.starts_with('0') {
                    zeros = zeros.max(1);
                }
                if self.flags.zero && !self.flags.left && self.precision.is_none() {
                    zeros = zeros.max(self.width.saturating_sub(prefix.len() + digits.len()));
                }
                self.pad(prefix, digits.as_bytes(), zeros, output);
            }
        }
        Ok(false)
    }

    fn float(
        &self,
        operand: Option<&[u8]>,
        output: &mut Vec<u8>,
        bad_operand: &mut impl FnMut(&[u8]),
    ) -> Result<bool, String> {
        let mut value = 0.0;
        if let Some(operand) = operand {
            let input = CString::new(operand).map_err(|_| "invalid numeric operand")?;
            if unsafe { zledsh_parse_double(input.as_ptr(), &mut value) } == 0 {
                bad_operand(operand);
            }
        }
        let mut format = String::from("%");
        for (enabled, flag) in [
            (self.flags.left, '-'),
            (self.flags.plus, '+'),
            (self.flags.space, ' '),
            (self.flags.alternate, '#'),
            (self.flags.zero, '0'),
        ] {
            if enabled {
                format.push(flag);
            }
        }
        format.push_str(&self.width.to_string());
        if let Some(precision) = self.precision {
            format.push('.');
            format.push_str(&precision.to_string());
        }
        format.push(char::from(self.kind));
        let format = CString::new(format).expect("validated floating-point format");
        // The format contains exactly one whitelisted conversion for a C double;
        // no argument supplies any part of the actual C format string.
        let size = unsafe { libc::snprintf(std::ptr::null_mut(), 0, format.as_ptr(), value) };
        let size = usize::try_from(size).map_err(|_| "cannot format floating-point value")?;
        let start = output.len();
        output.resize(start + size + 1, 0);
        let written = unsafe {
            libc::snprintf(
                output[start..].as_mut_ptr().cast(),
                size + 1,
                format.as_ptr(),
                value,
            )
        };
        if usize::try_from(written) != Ok(size) {
            output.truncate(start);
            return Err("cannot format floating-point value".into());
        }
        output.pop();
        Ok(false)
    }

    fn text(&self, text: &[u8], output: &mut Vec<u8>) {
        let length = self.precision.unwrap_or(text.len()).min(text.len());
        self.pad(b"", &text[..length], 0, output);
    }

    fn pad(&self, prefix: &[u8], text: &[u8], zeros: usize, output: &mut Vec<u8>) {
        let padding = self.width.saturating_sub(prefix.len() + zeros + text.len());
        if !self.flags.left {
            output.resize(output.len() + padding, b' ');
        }
        output.extend_from_slice(prefix);
        output.resize(output.len() + zeros, b'0');
        output.extend_from_slice(text);
        if self.flags.left {
            output.resize(output.len() + padding, b' ');
        }
    }
}

fn parse_number(shell: &Invocation<'_>, mut input: &[u8], signed: bool) -> (u64, bool, bool) {
    if let [b'\'' | b'"', rest @ ..] = input {
        if let [first, ..] = rest
            && first.is_ascii()
        {
            return (u64::from(*first), false, rest.len() == 1);
        }
        let mut number = 0;
        let mut decode =
            || unsafe { zledsh_character_number(rest.as_ptr().cast(), rest.len(), &mut number) };
        let width = if let Some(locale) = shell.character_locale() {
            locale.with(decode)
        } else {
            decode()
        };
        return (u64::from(number), false, width > 0 && width == rest.len());
    }
    input = input.trim_ascii_start();
    let negative = input.first() == Some(&b'-');
    if matches!(input.first(), Some(b'+' | b'-')) {
        input = &input[1..];
    }
    let radix = match input {
        [b'0', b'x' | b'X', next, ..] if next.is_ascii_hexdigit() => {
            input = &input[2..];
            16
        }
        [b'0', ..] => 8,
        _ => 10,
    };
    let max = if signed {
        i64::MAX as u64 + u64::from(negative)
    } else {
        u64::MAX
    };
    let mut value = 0u64;
    let (mut length, mut overflow) = (0, false);
    for byte in input {
        let Some(digit) = char::from(*byte).to_digit(radix) else {
            break;
        };
        length += 1;
        if let Some(next) = value
            .checked_mul(u64::from(radix))
            .and_then(|n| n.checked_add(u64::from(digit)))
            .filter(|n| *n <= max)
        {
            value = next;
        } else {
            value = max;
            overflow = true;
        }
    }
    if negative && !signed && !overflow {
        value = value.wrapping_neg();
    }
    (
        value,
        negative && signed && value != 0,
        !overflow && length != 0 && length == input.len(),
    )
}
