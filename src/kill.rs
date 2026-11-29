use std::{borrow::Cow, io};

pub(crate) enum Action<'a> {
    List(Option<&'a str>),
    Send(libc::c_int, &'a [String]),
}

pub(crate) fn parse(args: &[String]) -> Result<Action<'_>, String> {
    let strip_end = |args: &[String]| args.first().is_some_and(|arg| arg == "--");
    let (signal, operands) = match args {
        [flag, rest @ ..] if flag == "-l" => {
            let rest = &rest[usize::from(strip_end(rest))..];
            return match rest {
                [] => Ok(Action::List(None)),
                [status] => Ok(Action::List(Some(status))),
                _ => Err("-l takes at most one exit status".into()),
            };
        }
        [flag, name, rest @ ..] if flag == "-s" => (symbolic(name)?, rest),
        [flag, ..] if flag == "-s" => return Err("-s requires a signal name".into()),
        [flag, rest @ ..] if flag.starts_with('-') && flag != "--" => {
            let name = &flag[1..];
            let signal = if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()) {
                name.parse::<libc::c_int>()
                    .ok()
                    .and_then(shorthand_signal)
                    .ok_or_else(|| format!("unknown signal number: {name}"))?
            } else {
                // A full XSI signal name such as -stop takes precedence over
                // reading its initial lowercase s as the -s option.
                symbolic(name).or_else(|error| match name.strip_prefix('s') {
                    Some(attached) => symbolic(attached),
                    None => Err(error),
                })?
            };
            (signal, rest)
        }
        _ => (libc::SIGTERM, args),
    };
    let operands = &operands[usize::from(strip_end(operands))..];
    if operands.is_empty() {
        return Err("expected a process or job ID".into());
    }
    Ok(Action::Send(signal, operands))
}

fn shorthand_signal(number: libc::c_int) -> Option<libc::c_int> {
    // XSI numeric options are symbolic numbers; `-l` instead uses native numbers.
    match number {
        0 => Some(0),
        1 => Some(libc::SIGHUP),
        2 => Some(libc::SIGINT),
        3 => Some(libc::SIGQUIT),
        6 => Some(libc::SIGABRT),
        9 => Some(libc::SIGKILL),
        14 => Some(libc::SIGALRM),
        15 => Some(libc::SIGTERM),
        n => names().any(|(_, signal)| signal == n).then_some(n),
    }
}

pub(crate) fn names() -> impl Iterator<Item = (Cow<'static, str>, libc::c_int)> {
    const EXTRA: &[(&str, libc::c_int)] = &[
        ("IO", libc::SIGIO),
        #[cfg(target_os = "macos")]
        ("EMT", libc::SIGEMT),
        #[cfg(target_os = "macos")]
        ("INFO", libc::SIGINFO),
        #[cfg(target_os = "linux")]
        ("PWR", libc::SIGPWR),
        #[cfg(all(
            target_os = "linux",
            any(
                target_arch = "x86",
                target_arch = "x86_64",
                target_arch = "arm",
                target_arch = "aarch64"
            )
        ))]
        ("STKFLT", libc::SIGSTKFLT),
    ];
    let native = crate::traps::SIGNALS
        .iter()
        .copied()
        .filter(|&(_, n)| n != 0)
        .chain(EXTRA.iter().copied())
        .map(|(name, n)| (Cow::Borrowed(name), n));
    #[cfg(target_os = "linux")]
    let native = native.chain({
        let (min, max) = (libc::SIGRTMIN(), libc::SIGRTMAX());
        (min..=max).map(move |n| {
            let name = match n {
                _ if n == min => Cow::Borrowed("RTMIN"),
                _ if n == max => Cow::Borrowed("RTMAX"),
                _ => Cow::Owned(format!("RTMIN+{}", n - min)),
            };
            (name, n)
        })
    });
    native
}

fn symbolic(name: &str) -> Result<libc::c_int, String> {
    if name == "0" {
        return Ok(0);
    }
    names()
        .find(|(symbol, _)| symbol.eq_ignore_ascii_case(name))
        .map(|(_, n)| n)
        .ok_or_else(|| format!("unknown signal name: {name}"))
}

pub(crate) fn listing(status: Option<&str>) -> Result<String, String> {
    let Some(status) = status else {
        let mut listing = String::new();
        for (name, _) in names() {
            if !listing.is_empty() {
                listing.push(' ');
            }
            listing.push_str(&name);
        }
        listing.push('\n');
        return Ok(listing);
    };
    let number = status
        .parse::<libc::c_int>()
        .ok()
        .map(|n| if n > 128 { n - 128 } else { n });
    names()
        .find(|&(_, n)| Some(n) == number)
        .map(|(name, _)| format!("{name}\n"))
        .ok_or_else(|| format!("unknown signal or exit status: {status}"))
}

pub(crate) fn send(pid: libc::pid_t, signal: libc::c_int) -> io::Result<()> {
    if unsafe { libc::kill(pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, parse};

    #[test]
    fn xsi_shorthand_resolves_signal_numbers_and_keeps_negative_operand_after_double_dash() {
        for (flag, expected) in [
            ("-0", 0),
            ("-1", libc::SIGHUP),
            ("-2", libc::SIGINT),
            ("-3", libc::SIGQUIT),
            ("-6", libc::SIGABRT),
            ("-9", libc::SIGKILL),
            ("-14", libc::SIGALRM),
            ("-15", libc::SIGTERM),
            ("-tErM", libc::SIGTERM),
        ] {
            let args = [flag.into(), "--".into(), "-42".into()];
            let Action::Send(signal, operands) = parse(&args).unwrap() else {
                panic!("expected a send action for {flag}");
            };
            assert_eq!(signal, expected, "{flag}");
            assert_eq!(operands, ["-42"], "{flag}");
        }
        let args = ["--".into(), "-15".into()];
        let Action::Send(signal, operands) = parse(&args).unwrap() else {
            panic!("expected negative process group operand");
        };
        assert_eq!(signal, libc::SIGTERM);
        assert_eq!(operands, ["-15"]);
    }
}
