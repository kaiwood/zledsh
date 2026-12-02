use std::ffi::{CString, OsString};
use std::os::unix::ffi::OsStrExt;

use super::Invocation;
use super::descriptors::Descriptors;

impl Invocation<'_> {
    pub(super) fn test_builtin(&self, name: &str, args: &[OsString], fds: &Descriptors) -> u8 {
        let result = if name == "[" {
            match args.split_last() {
                Some((last, rest)) if last == "]" => self.test_expression(rest, fds),
                _ => Err("missing closing ]"),
            }
        } else {
            self.test_expression(args, fds)
        };
        match result {
            Ok(value) => u8::from(!value),
            Err(error) => {
                self.report_utility(&fds[2], name, error);
                2
            }
        }
    }

    fn test_expression(&self, args: &[OsString], fds: &Descriptors) -> Result<bool, &'static str> {
        use crate::condition::{file_binary, unary_os};

        // POSIX.1-2024 dispatches by operand count; in the three-operand
        // form a recognized binary operator takes precedence over '!'.
        match args {
            [] => Ok(false),
            [value] => Ok(!value.is_empty()),
            [op, value] => match op.to_str().unwrap_or_default() {
                "!" => Ok(value.is_empty()),
                "-t" => Ok(value
                    .to_str()
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|fd| {
                        fds.get(fd).map_or_else(
                            || i32::try_from(fd).is_ok_and(|fd| unsafe { libc::isatty(fd) == 1 }),
                            super::descriptors::Descriptor::is_terminal,
                        )
                    })),
                op @ ("-b" | "-c" | "-d" | "-e" | "-f" | "-g" | "-h" | "-L" | "-n" | "-p"
                | "-r" | "-S" | "-s" | "-u" | "-w" | "-x" | "-z") => Ok(unary_os(op, value)),
                _ => Err("unknown unary primary"),
            },
            [left, op, right] => match op.to_str().unwrap_or_default() {
                "=" => Ok(left == right),
                "!=" => Ok(left != right),
                op @ ("-ef" | "-nt" | "-ot") => Ok(file_binary(op, left, right)),
                op @ ("<" | ">") => {
                    let a = CString::new(left.as_bytes()).map_err(|_| "invalid string operand")?;
                    let b = CString::new(right.as_bytes()).map_err(|_| "invalid string operand")?;
                    let order =
                        self.with_matching_locale(|| crate::locale::Locale::collate(&a, &b));
                    Ok(if op == "<" {
                        order.is_lt()
                    } else {
                        order.is_gt()
                    })
                }
                op @ ("-eq" | "-ne" | "-gt" | "-ge" | "-lt" | "-le") => {
                    let (a, b) = (integer(left)?, integer(right)?);
                    Ok(match op {
                        "-eq" => a == b,
                        "-ne" => a != b,
                        "-gt" => a > b,
                        "-ge" => a >= b,
                        "-lt" => a < b,
                        _ => a <= b,
                    })
                }
                _ if left == "!" => self.test_expression(&args[1..], fds).map(|value| !value),
                _ => Err("unknown binary primary"),
            },
            [op, _, _, _] if op == "!" => self.test_expression(&args[1..], fds).map(|value| !value),
            _ => Err("invalid expression"),
        }
    }
}

fn integer(value: &OsString) -> Result<i64, &'static str> {
    value
        .to_str()
        .and_then(|value| value.trim_ascii().parse().ok())
        .ok_or("expected an integer")
}
