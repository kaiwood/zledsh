mod arithmetic;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod assistant;
mod brace;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod chatgpt;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod completion;
mod condition;
mod diagnostics;
mod directory;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod filter;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod foreground;
mod getopts;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod history;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod interactive;
mod kill;
mod locale;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod mail;
mod options;
mod pathname;
mod pattern;
mod process;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod prompt;
mod read_fields;
mod runtime;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod shell_context;
mod syntax;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod terminal_modes;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod transcript;
mod traps;
mod ulimit;
mod umask;

use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader},
    os::fd::{FromRawFd, RawFd},
    process::ExitCode,
};

const SHELL_FDS: usize = 10;
const SUBSHELL: &str = "--zledsh-subshell";
const SUBSTITUTION: &str = "--zledsh-substitution";
const PIPELINE_BUILTIN: &str = "--zledsh-pipeline-builtin";

/// Launch the standalone `zledsh` shell.
pub fn launch() -> ExitCode {
    if let Err(error) = traps::restore_entry_pipe() {
        eprintln!("zledsh: SIGPIPE: {error}");
        return 2.into();
    }
    let mut args = env::args_os();
    let name = args.next().unwrap_or_else(|| "zledsh".into());
    let mut args = args.peekable();
    if args.next_if(|arg| arg == PIPELINE_BUILTIN).is_some() {
        return run_pipeline_builtin(args);
    }
    let result = if args.next_if(|arg| arg == SUBSTITUTION).is_some() {
        runtime::Invocation::run_substitution()
    } else if args.next_if(|arg| arg == SUBSHELL).is_some() {
        run_subshell(args)
    } else {
        run_command(name, args)
    };
    match result {
        Ok(status) => status.into(),
        Err(error) => {
            eprint!("{}", diagnostics::Messages::startup().render(&error));
            2.into()
        }
    }
}

fn inherited_worker_state(value: &str) -> Option<File> {
    let fd = value.parse::<RawFd>().ok()?;
    if fd < SHELL_FDS as RawFd || !process::inherited_descriptor(fd) {
        return None;
    }
    // SAFETY: the launcher reserved and passed this inherited fd for worker state.
    Some(unsafe { File::from_raw_fd(fd) })
}

fn run_subshell(mut args: impl Iterator<Item = OsString>) -> Result<u8, String> {
    let closed = args
        .next()
        .and_then(|value| value.to_str()?.parse::<RawFd>().ok());
    let Some(closed @ 0..=7) = closed else {
        return Err("invalid subshell descriptor mask".into());
    };
    let state = args
        .next()
        .and_then(|value| inherited_worker_state(value.to_str()?))
        .ok_or("missing subshell worker state")?;
    runtime::Invocation::run_subshell(state, closed as u8)
}

fn run_pipeline_builtin(args: impl Iterator<Item = OsString>) -> ExitCode {
    let Ok(args) = args
        .map(OsString::into_string)
        .collect::<Result<Vec<_>, _>>()
    else {
        return 2.into();
    };
    let [closed, state_fd, name, ..] = args.as_slice() else {
        return 2.into();
    };
    let Ok(closed @ 0..=7) = closed.parse::<u8>() else {
        return 2.into();
    };
    if !runtime::is_builtin(name) {
        return 2.into();
    }
    if matches!(name.as_str(), "fg" | "bg" | "jobs" | "wait") {
        eprintln!("zledsh: {name}: not available in a pipeline stage");
        return 1.into();
    }
    let Some(state) = inherited_worker_state(state_fd) else {
        return 2.into();
    };
    let command = syntax::Command {
        line: 0,
        words: args
            .into_iter()
            .skip(2)
            .map(syntax::Word::literal)
            .collect(),
        redirects: Vec::new(),
        background: false,
        job_label: String::new(),
        compound: None,
    };
    let mut input = BufReader::with_capacity(1, process::Stdin);
    runtime::Invocation::run_pipeline_builtin(&command, &mut input, closed, state)
        .unwrap_or(2)
        .into()
}

fn run_command(
    name: OsString,
    mut args: std::iter::Peekable<impl Iterator<Item = OsString>>,
) -> Result<u8, String> {
    let mut option = args.next();
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    match option.as_deref().and_then(|arg| arg.to_str()) {
        Some("--filter") => return filter::run(args, false),
        Some("--chatgpt") if args.next_if(|arg| arg == "--filter").is_some() => {
            return filter::run(args, true);
        }
        _ => {}
    }
    let mut options = options::ShellOptions::default();
    let mut read_stdin = false;
    let mut command_string = false;
    loop {
        match option.as_deref().and_then(|arg| arg.to_str()) {
            Some(flag)
                if flag.len() > 1 && flag.starts_with(['-', '+']) && !flag.starts_with("--") =>
            {
                let enabled = flag.starts_with('-');
                let mut group = flag[1..].chars();
                while let Some(letter) = group.next() {
                    if letter == 'o' {
                        let attached = group.as_str();
                        if attached.is_empty() {
                            let name = args
                                .next()
                                .ok_or("-o and +o require an option name at invocation")?;
                            options.set_named(
                                name.to_str().ok_or("option name must be UTF-8")?,
                                enabled,
                            )?;
                        } else {
                            options.set_named(attached, enabled)?;
                        }
                        break;
                    }
                    match (letter, enabled) {
                        ('i', true) => options.interactive = true,
                        ('s', true) => read_stdin = true,
                        ('c', true) => command_string = true,
                        _ => options.set_short(letter, enabled)?,
                    }
                }
            }
            _ => break,
        }
        option = args.next();
    }
    let end_options = option
        .as_deref()
        .is_some_and(|arg| arg == "--" || arg == "-");
    if end_options {
        option = args.next();
    }
    let flag = if command_string {
        Some("-c")
    } else {
        option
            .as_deref()
            .and_then(|arg| arg.to_str())
            .filter(|_| !end_options)
    };
    let chatgpt = !read_stdin && !options.interactive && flag == Some("--chatgpt");
    // The next bytes may belong to a child reading fd 0 directly.
    let mut input = BufReader::with_capacity(1, process::Stdin);
    if !command_string && (option.is_none() || read_stdin || chatgpt) {
        if chatgpt && args.next().is_some() {
            return Err("--chatgpt does not take arguments".into());
        }
        let args = if read_stdin {
            if !end_options {
                if let Some(arg) = option
                    .as_ref()
                    .filter(|arg| arg.as_encoded_bytes().starts_with(b"-"))
                {
                    return Err(format!("unsupported option: {arg:?}"));
                }
            }
            positional_args(option.into_iter().chain(args))
        } else {
            Vec::new()
        };
        let display_name = name.to_string_lossy();
        let mut invocation = runtime::Invocation::new(&display_name, &args).with_arg0(&name);
        invocation.options = options;
        process::enable_blocking_stdin().map_err(|error| error.to_string())?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            use std::io::IsTerminal;
            if io::stdin().is_terminal() && io::stderr().is_terminal() {
                return interactive::run(&mut invocation, &mut input, chatgpt)
                    .map_err(|error| error.to_string());
            }
            if options.interactive {
                return interactive::run_without_terminal(&mut invocation, &mut input)
                    .map_err(|error| error.to_string());
            }
        }
        if chatgpt {
            return Err("--chatgpt requires an interactive terminal on macOS or Linux".into());
        }
        let result = run_input(&mut invocation, &mut input, None, false);
        return Ok(invocation.finish(&mut input, result));
    }
    let option = option.as_ref().ok_or("-c requires a command")?;
    match flag {
        Some("--help") => {
            println!("Usage: zledsh [-i] [-c command [name [args...]]]");
            println!("       zledsh [-i] [--] script [args...]");
            println!("       zledsh [-i] -s [--] [args...]");
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                println!("       zledsh --chatgpt | --chatgpt-sign-out");
                println!("       zledsh [--chatgpt] --filter instruction");
            }
            Ok(0)
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        Some("--chatgpt-sign-out") if !options.interactive => {
            if args.next().is_some() {
                return Err("--chatgpt-sign-out does not take arguments".into());
            }
            if chatgpt::sign_out().map_err(|error| error.to_string())? {
                println!("Signed out of ChatGPT on this machine.");
            } else {
                println!("No saved ChatGPT session.");
            }
            Ok(0)
        }
        Some("-c") => {
            process::enable_blocking_stdin().map_err(|error| error.to_string())?;
            let name = args.next().unwrap_or(name);
            let display_name = name.to_string_lossy();
            let args = positional_args(args);
            let mut invocation = runtime::Invocation::new(&display_name, &args).with_arg0(&name);
            invocation.options = options;
            let source = invocation
                .source_encoding
                .encode(option.as_encoded_bytes())
                .map_err(|_| "-c command must be UTF-8")?;
            load_forced_startup(options.interactive, &mut invocation, &mut input)?;
            let result = if invocation.exited {
                Ok(invocation.status)
            } else if source.is_empty() {
                Ok(0)
            } else {
                invocation
                    .run_command_string(&source, &mut input)
                    .map(|()| invocation.status)
            };
            Ok(invocation.finish(&mut input, result))
        }
        _ if end_options || !option.as_encoded_bytes().starts_with(b"-") => {
            let path = option.to_string_lossy();
            let args = positional_args(args);
            let script = match File::open(option) {
                Ok(script) => script,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let messages = diagnostics::Messages::startup();
                    eprint!(
                        "{}",
                        messages.render(&format!("{path}: {}", messages.io(&error)))
                    );
                    return Ok(127);
                }
                Err(error) => return Err(format!("{path}: {error}")),
            };
            process::enable_blocking_stdin().map_err(|error| error.to_string())?;
            let mut invocation = runtime::Invocation::new(&path, &args).with_arg0(option);
            invocation.options = options;
            load_forced_startup(options.interactive, &mut invocation, &mut input)?;
            let result = run_input(
                &mut invocation,
                &mut input,
                Some((&path, BufReader::new(script))),
                options.interactive,
            )
            .map_err(|error| format!("{path}: {error}"));
            Ok(invocation.finish(&mut input, result))
        }
        _ => Err(format!("unsupported option: {}", option.to_string_lossy())),
    }
}

fn load_forced_startup(
    force: bool,
    invocation: &mut runtime::Invocation<'_>,
    input: &mut impl BufRead,
) -> Result<(), String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if force {
        interactive::load_startup(invocation, input).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn positional_args(args: impl Iterator<Item = OsString>) -> Vec<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;
    args.map(OsString::into_vec).collect()
}

fn run_input(
    invocation: &mut runtime::Invocation<'_>,
    input: &mut impl BufRead,
    mut script: Option<(&str, BufReader<File>)>,
    interactive: bool,
) -> Result<u8, String> {
    let mut source = String::new();
    let mut first_line = 1;
    while !invocation.exited {
        let start = source.len();
        let read = match &mut script {
            Some((_, script)) => invocation.source_encoding.read_line(script, &mut source),
            None => invocation.read_stdin_line(input, &mut source),
        };
        let count = match read {
            Ok(count) => count,
            Err(error) => {
                let mut label = String::new();
                if let Some((path, _)) = &script {
                    label = format!("{path}: ");
                }
                return Ok(invocation
                    .command_read_failed(&format!("{label}{}", invocation.messages().io(&error))));
            }
        };
        invocation.verbose_input(&source[start..]);
        if count == 0 && source.is_empty() {
            break;
        }
        match invocation.parse_at(&source, count != 0, first_line) {
            Ok(commands) => invocation.run(&commands, input),
            Err(syntax::ParseError::Incomplete(_)) if count != 0 => continue,
            Err(error) if interactive => {
                invocation.report_input_error(&invocation.syntax_diagnostic(error.message()));
                invocation.status = 2;
            }
            Err(error) => return Err(invocation.syntax_diagnostic(error.message()).into_owned()),
        }
        first_line += source.bytes().filter(|&byte| byte == b'\n').count();
        source.clear();
    }
    Ok(invocation.status)
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod test_terminal;
