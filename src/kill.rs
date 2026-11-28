use std::io;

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
                    .filter(|number| *number == 0 || names().any(|(_, signal)| signal == *number))
                    .ok_or_else(|| format!("unknown signal number: {name}"))?
            } else {
                symbolic(name)?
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

fn names() -> impl Iterator<Item = (&'static str, libc::c_int)> {
    let standard = crate::traps::SIGNALS
        .iter()
        .copied()
        .filter(|&(_, n)| n != 0);
    #[cfg(target_os = "linux")]
    let standard = standard.chain([("RTMIN", libc::SIGRTMIN()), ("RTMAX", libc::SIGRTMAX())]);
    standard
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
        return Ok(names().map(|(name, _)| name).collect::<Vec<_>>().join(" ") + "\n");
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
