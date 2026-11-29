use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;

use super::Invocation;
use super::descriptors::Descriptors;

impl Invocation<'_> {
    pub(super) fn print_builtin(
        &mut self,
        name: &str,
        args: &[String],
        operands: &[OsString],
        descriptors: &Descriptors,
    ) -> u8 {
        let text = if name == "print" {
            print(args).map(String::into_bytes)
        } else {
            let operands = match operands {
                [flag, rest @ ..] if flag == "--" => rest,
                _ => operands,
            };
            printf(operands)
        };
        match text.and_then(|text| descriptors[1].write_bytes(&text).map_err(|e| e.to_string())) {
            Ok(()) => 0,
            Err(error) => {
                if name == "printf" {
                    self.report_utility(&descriptors[2], name, &error.to_string());
                } else {
                    self.report(&descriptors[2], &format!("{name}: {error}"));
                }
                1
            }
        }
    }
}

fn print(args: &[String]) -> Result<String, String> {
    let mut args = args.iter().peekable();
    let (mut newline, mut raw) = (true, false);
    while let Some(option) = args.next_if(|arg| arg.starts_with('-') && arg.len() > 1) {
        if option == "--" {
            break;
        }
        for flag in option[1..].chars() {
            match flag {
                'n' => newline = false,
                'r' => raw = true,
                _ => return Err(format!("unsupported option: -{flag}")),
            }
        }
    }
    let mut output = String::new();
    for (index, arg) in args.enumerate() {
        if index != 0 {
            output.push(' ');
        }
        if raw {
            output.push_str(arg);
            continue;
        }
        let mut chars = arg.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                output.push(ch);
                continue;
            }
            let escaped = match chars.next() {
                Some('a') => '\x07',
                Some('b') => '\x08',
                Some('c') => return Ok(output),
                Some('e') => '\x1b',
                Some('f') => '\x0c',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('v') => '\x0b',
                Some('\\') => '\\',
                Some(other) => {
                    output.push('\\');
                    other
                }
                None => '\\',
            };
            output.push(escaped);
        }
    }
    if newline {
        output.push('\n');
    }
    Ok(output)
}

fn printf(args: &[OsString]) -> Result<Vec<u8>, String> {
    let Some((format, args)) = args.split_first() else {
        return Err("expected a format".into());
    };
    let format = format.to_str().ok_or("expected a UTF-8 format")?;
    let mut output = Vec::new();
    let mut args = args.iter();
    loop {
        let mut format = format.bytes();
        let mut consumes_arguments = false;
        while let Some(ch) = format.next() {
            match ch {
                b'%' => match format.next() {
                    Some(b'%') => output.push(b'%'),
                    Some(b's') => {
                        consumes_arguments = true;
                        if let Some(arg) = args.next() {
                            output.extend_from_slice(arg.as_bytes());
                        }
                    }
                    _ => return Err("only %s and %% are supported".into()),
                },
                b'\\' => match format.next() {
                    Some(b'n') => output.push(b'\n'),
                    Some(b'r') => output.push(b'\r'),
                    Some(b't') => output.push(b'\t'),
                    Some(b'\\') => output.push(b'\\'),
                    _ => return Err("unsupported format escape".into()),
                },
                ch => output.push(ch),
            }
        }
        if args.len() == 0 || !consumes_arguments {
            return Ok(output);
        }
    }
}
