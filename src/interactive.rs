mod editor;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::{env, fs};

use crate::history::History;
use crate::runtime::Invocation;
use crate::shell_context::{LastCommand, ShellContext};
use crate::syntax::{self, ParseError};
use crate::terminal_modes::TTY;
use crate::transcript::{self, Transcript};
use crate::{chatgpt, foreground::Foreground};

use self::editor::{CommandReadError, EditorTerminal, Line, read_key_byte, write_prompt};

pub(crate) fn run(
    invocation: &mut Invocation<'_>,
    input: &mut impl BufRead,
    connect_chatgpt: bool,
) -> io::Result<u8> {
    if matching_identity() && supports_editor(invocation) {
        return transcript::run(|transcript| {
            run_shell(invocation, input, connect_chatgpt, transcript, None, true)
        });
    }
    run_shell(invocation, input, connect_chatgpt, None, None, true)
}

fn supports_editor(invocation: &Invocation<'_>) -> bool {
    invocation.source_encoding.uses_utf8() && invocation.variable("TERM").as_deref() != Some("dumb")
}

pub(crate) fn run_without_terminal(
    invocation: &mut Invocation<'_>,
    input: &mut impl BufRead,
) -> io::Result<u8> {
    run_shell(invocation, input, false, None, None, false)
}

// A canonical terminal can return zero for VEOF without closing the stream.
// A hung-up terminal cannot accept another command, so do not reprompt there.
fn terminal_input_can_continue() -> bool {
    let mut descriptor = libc::pollfd {
        fd: TTY,
        events: libc::POLLIN,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut descriptor, 1, 0) };
    ready >= 0 && descriptor.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) == 0
}

fn run_shell(
    invocation: &mut Invocation<'_>,
    input: &mut impl BufRead,
    connect_chatgpt: bool,
    mut transcript: Option<Transcript>,
    session: Option<Arc<chatgpt::Session>>,
    terminal: bool,
) -> io::Result<u8> {
    if terminal {
        invocation.foreground = Some(Foreground::new()?);
    }
    invocation.diagnostic_marker = transcript
        .as_ref()
        .map(|capture| std::path::absolute(capture.marker()))
        .transpose()?;
    load_startup(invocation, input)?;
    if invocation.exited {
        return Ok(invocation.finish(input, Ok(invocation.status)));
    }
    let mut editor = if terminal && supports_editor(invocation) {
        Some(EditorTerminal::new()?)
    } else {
        None
    };
    let mut chatgpt = if connect_chatgpt {
        if !matching_identity() {
            return Err(io::Error::other(
                "ChatGPT sign-in is unavailable when real and effective IDs differ",
            ));
        }
        let editor = editor.as_ref().ok_or_else(|| {
            io::Error::other("--chatgpt requires the line editor (TERM must not be dumb)")
        })?;
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other("ChatGPT sign-in requires an absolute HOME"))?;
        let model = invocation.variable("ZLEDSH_CHATGPT_MODEL");
        let effort = invocation.variable("ZLEDSH_CHATGPT_REASONING_EFFORT");
        eprintln!("Connecting to ChatGPT. If sign-in is needed, continue in your browser.");
        match run_chatgpt_task(editor, input, move |cancelled| {
            chatgpt::Session::connect(&home, model.as_deref(), effort.as_deref(), true, cancelled)
        })? {
            Some(Ok(session)) => {
                eprintln!("Connected to ChatGPT (model: {}).", session.model);
                Some(Arc::new(session))
            }
            Some(Err(error)) => return Err(io::Error::other(error.to_string())),
            None => {
                eprintln!("^C\nChatGPT sign-in cancelled");
                return Ok(130);
            }
        }
    } else {
        session
    };
    let script_input = !terminal && !io::stdin().is_terminal();
    let mut had_commands = false;
    let mut source = String::new();
    let mut history = invocation
        .interactive_history
        .take()
        .unwrap_or_else(|| History::new(invocation));
    let mut mail = crate::mail::Mail::default();
    let mut pending_draft = String::new();
    let mut last_command = None;
    let mut conversation = chatgpt::Conversation::default();
    while !invocation.exited {
        if let Some(foreground) = &mut invocation.foreground {
            foreground.notify(true)?;
        }
        if source.is_empty() {
            history.refresh();
        }
        if source.is_empty() && matching_identity() {
            for notice in mail.check(invocation, std::time::Instant::now()) {
                eprintln!("{notice}");
            }
        }
        let mut prompt = crate::prompt::render(invocation, !source.is_empty(), history.next);
        if history.paused {
            prompt.insert_str(0, "[private] ");
        }
        let start = source.len();
        let primary = source.is_empty();
        let mut input_pending = false;
        if let Some(editor) = &mut editor {
            let (line, pending) = match editor.read_line(
                input,
                &prompt,
                &mut history,
                primary,
                invocation,
                std::mem::take(&mut pending_draft),
            ) {
                Ok(result) => result,
                Err(error)
                    if error
                        .get_ref()
                        .is_some_and(|cause| cause.is::<CommandReadError>()) =>
                {
                    let status = invocation.command_read_failed(&invocation.messages().io(&error));
                    return Ok(invocation.finish(input, Ok(status)));
                }
                Err(error) => return Err(error),
            };
            input_pending = pending;
            match line {
                Line::Submitted(line) => source.push_str(
                    &invocation
                        .source_encoding
                        .encode(line.as_bytes())
                        .expect("UTF-8 editor input"),
                ),
                Line::ViEdited(line) => {
                    let Ok(edited) = invocation.source_encoding.encode(line.as_bytes()) else {
                        unreachable!("vi returned UTF-8 input");
                    };
                    invocation.interactive_history = Some(history);
                    invocation.run_vi_edit(&edited, input);
                    history = invocation
                        .interactive_history
                        .take()
                        .expect("interactive history");
                    last_command = None;
                    continue;
                }
                Line::Cancelled => {
                    source.clear();
                    invocation.status = 130;
                    continue;
                }
                Line::EofKey if invocation.options.ignoreeof => {
                    eprintln!("zledsh: use exit to leave the shell");
                    continue;
                }
                Line::End | Line::EofKey => break,
            }
        } else {
            write_prompt(&mut io::stderr().lock(), &prompt)?;
            if invocation.options.notify
                && invocation.options.monitor.unwrap_or(false)
                && invocation.reads_inherited_stdin()
                && editor::wait_for_input(invocation)?
            {
                invocation.dispatch_idle_traps(input);
                continue;
            }
            let count = match invocation.read_stdin_line(input, &mut source) {
                Ok(count) => count,
                Err(error) => {
                    let status = invocation.command_read_failed(&invocation.messages().io(&error));
                    return Ok(invocation.finish(input, Ok(status)));
                }
            };
            if count == 0 {
                if terminal && invocation.options.ignoreeof && terminal_input_can_continue() {
                    eprintln!("zledsh: use exit to leave the shell");
                    continue;
                }
                break;
            }
        }
        invocation.verbose_input(&source[start..]);
        let (prefix, mode) = if source.starts_with("??") {
            ("??", chatgpt::Mode::Execute)
        } else {
            ("?", chatgpt::Mode::Draft)
        };
        if let Some(instruction) = source
            .strip_prefix(prefix)
            .filter(|_| primary && !invocation.options.plainprompt)
        {
            had_commands = true;
            if history.paused {
                eprintln!(
                    "Shell agent unavailable while history is paused. Use history resume first."
                );
            } else if instruction.trim().is_empty() {
                eprintln!("Shell prompt instruction required after {prefix}");
            } else if let Some(editor) = &editor {
                history.record(&source);
                let context = ShellContext::current(last_command.as_ref());
                let program = invocation.variable("ZLEDSH_ASSISTANT_EXEC");
                if let Some(program) = program.filter(|_| chatgpt.is_none() && !connect_chatgpt) {
                    if mode == chatgpt::Mode::Execute {
                        eprintln!(
                            "zledsh: ?? requires the built-in ChatGPT assistant; use ? to draft with the local provider"
                        );
                    } else {
                        pending_draft = ask(
                            editor,
                            Path::new(&program),
                            (instruction.trim(), &context),
                            invocation,
                            input,
                            &mut history,
                        )?;
                    }
                } else if matching_identity() {
                    let mut shell = AgentShell {
                        invocation,
                        transcript: transcript.as_mut(),
                        last_command: &mut last_command,
                        draft: &mut pending_draft,
                        history: &mut history,
                    };
                    match ask_chatgpt(
                        editor,
                        input,
                        &mut chatgpt,
                        &mut shell,
                        conversation.begin(mode, instruction.trim(), &context),
                    )? {
                        Some(Ok(answer)) => {
                            conversation.remember(mode, instruction.trim(), &answer);
                            show_answer(&answer);
                        }
                        Some(Err(error)) => eprintln!("zledsh: ChatGPT: {error}"),
                        None => eprintln!("^C\nturn cancelled"),
                    }
                } else {
                    eprintln!("zledsh: ChatGPT is unavailable when real and effective IDs differ");
                }
            } else {
                eprintln!("zledsh: assistant requires the line editor");
            }
            source.clear();
            continue;
        }
        if !invocation.options.plainprompt && history.control(&source) {
            had_commands = true;
            if history.paused {
                last_command = None;
                conversation.clear();
                if let Some(editor) = &mut editor {
                    editor.clear_kill_ring();
                }
            }
            source.clear();
            continue;
        }
        let parsed = invocation.parse(&source, true);
        if matches!(parsed, Err(ParseError::Incomplete(_))) {
            continue;
        }
        had_commands |= !matches!(&parsed, Ok(commands) if commands.is_empty());
        let record_context =
            !history.paused && !matches!(&parsed, Ok(commands) if commands.is_empty());
        let mut capture = transcript
            .as_mut()
            .filter(|_| record_context && editor.is_some());
        if let Some(capture) = &mut capture {
            capture.begin(input_pending)?;
        }
        let started = std::time::Instant::now();
        invocation.listed_history = false;
        invocation.replayed_history = false;
        match parsed {
            Ok(commands) => {
                invocation.interactive_history = Some(history);
                invocation.run(&commands, input);
                history = invocation
                    .interactive_history
                    .take()
                    .expect("interactive history");
            }
            Err(error) => {
                invocation.report_input_error(&invocation.syntax_diagnostic(error.message()));
                invocation.status = 2;
            }
        }
        let output = match capture {
            Some(capture) => capture.finish()?.filter(|_| !invocation.listed_history),
            None => None,
        };
        let source_bytes = invocation.source_encoding.decode(&source);
        let history_source = String::from_utf8_lossy(&source_bytes);
        if !invocation.replayed_history {
            history.record_timed(&source_bytes, started);
        }
        if record_context && !invocation.replayed_history {
            last_command = Some(LastCommand {
                source: history_source.trim_end_matches('\n').to_owned(),
                output,
                status: invocation.status,
            });
        }
        source.clear();
    }
    if !source.is_empty() {
        // EOF completes a logical line ending in a removed continuation.
        match invocation.parse(&source, false) {
            Ok(commands) => {
                had_commands |= !commands.is_empty();
                invocation.interactive_history = Some(history);
                invocation.run(&commands, input);
            }
            Err(error) => {
                had_commands = true;
                let message = match error {
                    ParseError::Incomplete(_) => "incomplete command at end of input",
                    _ => error.message(),
                };
                invocation.report_input_error(&invocation.syntax_diagnostic(message));
                invocation.status = 2;
            }
        }
    }
    let status = if script_input && !had_commands {
        0
    } else {
        invocation.status
    };
    Ok(invocation.finish(input, Ok(status)))
}

struct AgentShell<'a, 'invocation> {
    invocation: &'a mut Invocation<'invocation>,
    transcript: Option<&'a mut Transcript>,
    last_command: &'a mut Option<LastCommand>,
    draft: &'a mut String,
    history: &'a mut History,
}

impl AgentShell<'_, '_> {
    fn act(
        &mut self,
        action: chatgpt::Action,
        terminal: &mut impl Write,
        input: &mut impl BufRead,
    ) -> io::Result<serde_json::Value> {
        use serde_json::json;
        let command = match action {
            chatgpt::Action::Prepare(command) => {
                *self.draft = command;
                return Ok(json!({"prepared": true, "executed": false}));
            }
            chatgpt::Action::Run(command) | chatgpt::Action::Display(command) => command,
        };
        let source = self
            .invocation
            .source_encoding
            .encode(command.as_bytes())
            .expect("UTF-8 assistant input");
        let script = match self.invocation.parse(&source, false) {
            Ok(script) => script,
            Err(error) => return Ok(json!({"error": error.message()})),
        };
        let prompt = crate::prompt::render(self.invocation, false, self.history.next);
        writeln!(terminal, "{prompt}{command}")?;
        terminal.flush()?;
        if let Some(capture) = &mut self.transcript {
            // This handshake flushes the command echo on the real terminal before execution.
            capture.begin(transcript::input_pending())?;
        }
        let started = std::time::Instant::now();
        self.invocation.listed_history = false;
        self.invocation.replayed_history = false;
        self.invocation.interactive_history = Some(std::mem::take(self.history));
        self.invocation.run_agent_command(&script, input);
        *self.history = self
            .invocation
            .interactive_history
            .take()
            .expect("interactive history");
        if !self.invocation.replayed_history {
            self.history.record_timed(&command, started);
        }
        let output = match &mut self.transcript {
            Some(capture) => capture
                .finish_agent()?
                .filter(|_| !self.invocation.listed_history),
            None => None,
        };
        let status = self.invocation.status;
        let result = json!({
            "exit_status": status,
            "cwd": env::current_dir().ok().map(|path| path.to_string_lossy().into_owned()),
            "output": output,
        });
        if !self.invocation.replayed_history {
            *self.last_command = Some(LastCommand {
                source: command,
                output,
                status,
            });
        }
        Ok(result)
    }
}

fn ask_chatgpt(
    editor: &EditorTerminal,
    input: &mut impl BufRead,
    session: &mut Option<Arc<chatgpt::Session>>,
    shell: &mut AgentShell<'_, '_>,
    turn: Result<chatgpt::Turn, chatgpt::Error>,
) -> io::Result<Option<Result<String, chatgpt::Error>>> {
    let mut turn = match turn {
        Ok(turn) => turn,
        Err(error) => return Ok(Some(Err(error))),
    };
    if session.is_none() {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let model = shell.invocation.variable("ZLEDSH_CHATGPT_MODEL");
        let effort = shell.invocation.variable("ZLEDSH_CHATGPT_REASONING_EFFORT");
        match run_chatgpt_task(editor, input, move |cancelled| {
            chatgpt::Session::connect(
                home.as_deref()
                    .ok_or(chatgpt::Error::Message("ChatGPT requires an absolute HOME"))?,
                model.as_deref(),
                effort.as_deref(),
                false,
                cancelled,
            )
        })? {
            Some(Ok(connected)) => *session = Some(Arc::new(connected)),
            Some(Err(error)) => return Ok(Some(Err(error))),
            None => return Ok(None),
        }
    }
    let session = session.as_ref().unwrap();
    loop {
        let session = Arc::clone(session);
        // Move the stateless request history to the worker and back; only
        // the interactive thread can act on a completed tool call.
        let Some(response) = run_chatgpt_task(editor, input, move |cancelled| {
            let reply = session.respond(&turn, cancelled)?;
            Ok((turn, reply))
        })?
        else {
            return Ok(None);
        };
        let (mut previous, reply) = match response {
            Ok(result) => result,
            Err(error) => return Ok(Some(Err(error))),
        };
        let mut io_error = None;
        let mut interrupted = false;
        let result = previous.advance(reply, |action| {
            match shell.act(action, &mut io::stderr(), input) {
                Ok(result) => {
                    interrupted = result["exit_status"] == 130;
                    result
                }
                Err(error) => {
                    io_error = Some(error);
                    serde_json::Value::Null
                }
            }
        });
        if let Some(error) = io_error {
            return Err(error);
        }
        if shell.invocation.exited {
            return Ok(Some(Ok(String::new())));
        }
        if interrupted {
            return Ok(None);
        }
        match result {
            Ok(None) => turn = previous,
            Ok(Some(answer)) => return Ok(Some(Ok(answer))),
            Err(error) => return Ok(Some(Err(error))),
        }
    }
}

fn ask(
    editor: &EditorTerminal,
    program: &Path,
    (instruction, context): (&str, &ShellContext),
    invocation: &mut Invocation<'_>,
    input: &mut impl BufRead,
    history: &mut History,
) -> io::Result<String> {
    use crate::assistant::Turn;
    let result =
        editor.with_editor_mode(|| crate::assistant::turn(program, instruction, context))?;
    match result {
        Ok(Turn::Reply {
            answer,
            draft,
            directory,
        }) => {
            if !directory.is_empty() {
                let command = syntax::Command {
                    line: 0,
                    words: ["cd", &directory]
                        .into_iter()
                        .map(|text| syntax::Word::literal(text.into()))
                        .collect(),
                    redirects: Vec::new(),
                    background: false,
                    job_label: Vec::new(),
                    compound: None,
                };
                invocation.run_pipeline(&[command], input);
                history.record(format!("cd {}", crate::runtime::quote_value(&directory)));
            }
            show_answer(&answer);
            Ok(draft)
        }
        Ok(Turn::Cancelled) => {
            eprintln!("^C\nturn cancelled");
            Ok(String::new())
        }
        Err(error) => {
            eprintln!("zledsh: assistant: {error}");
            Ok(String::new())
        }
    }
}

fn show_answer(answer: &str) {
    if !answer.is_empty() {
        let safe: String = answer
            .chars()
            .filter(|ch| !ch.is_control() || *ch == '\n')
            .collect();
        println!("{safe}");
    }
}

pub(crate) fn matching_identity() -> bool {
    unsafe { libc::getuid() == libc::geteuid() && libc::getgid() == libc::getegid() }
}

pub(crate) fn load_startup(
    invocation: &mut Invocation<'_>,
    input: &mut impl BufRead,
) -> io::Result<()> {
    invocation.options.interactive = true;
    invocation.options.monitor.get_or_insert(true);
    invocation.start_interactive_signals()?;
    // Do not run user startup files if real and effective IDs differ.
    if !matching_identity() {
        return Ok(());
    }
    let startup = invocation.variable("ENV");
    load_zledshrc(invocation, input);
    if let Some(value) = startup.filter(|_| !invocation.exited) {
        match invocation.parameter_text(&value) {
            Ok(path) if Path::new(&path).is_file() => load_rc(Path::new(&path), invocation, input),
            Ok(_) => {}
            Err(error) => eprintln!("zledsh: ENV: {error}"),
        }
    }
    Ok(())
}

fn load_zledshrc(invocation: &mut Invocation<'_>, input: &mut impl BufRead) {
    let home = env::var_os("HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let primary = env::var_os("KWARD_CONFIG_PATH")
        .filter(|path| !path.is_empty())
        .and_then(|path| Path::new(&path).parent().map(|dir| dir.join("zledshrc")))
        .or_else(|| home.as_ref().map(|path| path.join(".kward/zledshrc")));
    let personal = home.map(|path| path.join(".zledshrc"));
    if let Some(path) = &primary {
        load_rc(path, invocation, input);
    }
    if invocation.exited || personal == primary {
        return;
    }
    if let Some(path) = &personal {
        load_rc(path, invocation, input);
    }
}

fn load_rc(path: &Path, invocation: &mut Invocation<'_>, input: &mut impl BufRead) {
    match fs::read(path).and_then(|bytes| {
        invocation
            .source_encoding
            .encode(&bytes)
            .map(|source| source.into_owned())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }) {
        Ok(source) => {
            if let Err(error) = invocation.run_source(&source, input) {
                eprintln!("zledsh: {}: {error}", path.display());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => eprintln!("zledsh: {}: {error}", path.display()),
    }
}

fn run_chatgpt_task<T: Send + 'static>(
    editor: &EditorTerminal,
    input: &mut impl BufRead,
    task: impl FnOnce(&AtomicBool) -> Result<T, chatgpt::Error> + Send + 'static,
) -> io::Result<Option<Result<T, chatgpt::Error>>> {
    editor.with_editor_mode(|| wait_for_chatgpt_task(input, task))?
}

// A cancelled blocking HTTP request may still be unwinding. Do not start
// another worker until it exits (HTTP requests have a global timeout).
fn wait_for_chatgpt_task<T: Send + 'static>(
    input: &mut impl BufRead,
    task: impl FnOnce(&AtomicBool) -> Result<T, chatgpt::Error> + Send + 'static,
) -> io::Result<Option<Result<T, chatgpt::Error>>> {
    static ACTIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let (tx, rx) = mpsc::sync_channel(1);
    let (ready, started) = mpsc::sync_channel(0);
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_flag = Arc::clone(&cancelled);
    std::thread::Builder::new()
        .name("zledsh-chatgpt".into())
        .spawn(move || {
            let guard = ACTIVE.try_lock();
            if ready.send(guard.is_ok()).is_err() || guard.is_err() {
                return;
            }
            let result = task(&worker_flag);
            drop(guard);
            let _ = tx.send(result);
        })?;
    if !started.recv().unwrap_or(false) {
        return Ok(Some(Err(chatgpt::Error::Message(
            "previous request is still ending; try again shortly",
        ))));
    }
    let result = (|| loop {
        let mut fd = libc::pollfd {
            fd: TTY,
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut fd, 1, 50) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fd.revents != 0 && matches!(read_key_byte(input)?, None | Some(3 | 4)) {
            return Ok(None);
        }
        match rx.try_recv() {
            Ok(value) => return Ok(Some(value)),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(io::Error::other("ChatGPT worker stopped"));
            }
        }
    })();
    cancelled.store(true, Ordering::Relaxed);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    mod hosted_pty;

    #[test]
    fn shell_tool_prints_before_execution_and_drafts_do_not_execute() {
        let work = tempfile::tempdir().unwrap();
        let path = work.path().join("foo.txt");
        let command = format!("/usr/bin/touch '{}'", path.display());
        let mut invocation = Invocation::new("zledsh", &[]);
        invocation
            .run_source("unset HISTFILE", &mut io::empty())
            .unwrap();
        let mut history = History::new(&invocation);
        let mut draft = String::new();
        let mut last_command = None;
        let mut shell = AgentShell {
            invocation: &mut invocation,
            transcript: None,
            last_command: &mut last_command,
            draft: &mut draft,
            history: &mut history,
        };
        let mut display = BeforeExecution {
            path: &path,
            text: Vec::new(),
            flushed: false,
        };
        let prepared = shell
            .act(
                chatgpt::Action::Prepare(command.clone()),
                &mut display,
                &mut io::empty(),
            )
            .unwrap();
        assert_eq!(prepared["executed"], false);
        assert!(!path.exists());
        assert!(display.text.is_empty());
        assert_eq!(*shell.draft, command);
        shell.draft.clear();
        let run = shell
            .act(
                chatgpt::Action::Run(command.clone()),
                &mut display,
                &mut io::empty(),
            )
            .unwrap();
        assert_eq!(run["exit_status"], 0);
        assert!(display.flushed);
        assert!(
            String::from_utf8(display.text)
                .unwrap()
                .ends_with(&format!("{command}\n"))
        );
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        assert_eq!(last_command.unwrap().source, command);
        assert_eq!(history.entries().collect::<Vec<_>>(), [command.as_bytes()]);
    }

    struct BeforeExecution<'a> {
        path: &'a Path,
        text: Vec<u8>,
        flushed: bool,
    }

    impl Write for BeforeExecution<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.text.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            assert!(
                !self.path.exists(),
                "command ran before its echo was flushed"
            );
            self.flushed = true;
            Ok(())
        }
    }
}
