use super::*;
use serde_json::{Value, json};
use std::io::Read;
use std::process::Stdio;
use std::time::Duration;

const HELLO_SCRIPT: &str = "#!/bin/sh\necho Hello, World!\n";
const WRITE_HELLO: &str = "printf '%s\\n' '#!/bin/sh' 'echo Hello, World!' > hello.sh";

const COUNT_RUST: &str = "find src -type f -name '*.rs' | wc -l";
const DRAFT_CHATTER: &str = "Unexpected draft narration";
const WRITE_AND_RUN: &str = "Write a simple HelloWorld shell script to hello.sh, then execute it";

#[test]
fn hosted_turns_in_a_real_terminal() {
    const CHILD: &str = "ZLEDSH_TEST_HOSTED_PTY_CHILD";
    if env::var_os(CHILD).is_some() {
        let status = transcript::run(|transcript| {
            let mut shell = Invocation::new("zledsh", &[]);
            let mut input = io::BufReader::with_capacity(1, crate::process::Stdin);
            let session = chatgpt::Session::fixture(respond);
            std::process::exit(i32::from(
                run_shell(
                    &mut shell,
                    &mut input,
                    false,
                    transcript,
                    Some(Arc::new(session)),
                    true,
                )
                .unwrap(),
            ));
        })
        .unwrap();
        assert_eq!(status, 0);
        return;
    }

    let work = tempfile::tempdir().unwrap();
    let name =
        concat!(module_path!(), "::hosted_turns_in_a_real_terminal").trim_start_matches("zledsh::");
    let mut child = crate::test_terminal::test_command(name, true)
        .current_dir(work.path())
        .envs([
            ("HOME", work.path().to_str().unwrap()),
            ("TERM", "xterm"),
            ("PROMPT", "test> "),
            ("HISTFILE", "history.jsonl"),
        ])
        .env(CHILD, "1")
        .env_remove("ENV")
        .env_remove("KWARD_CONFIG_PATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = child.stdin.take().unwrap();
    let mut reader = io::BufReader::new(child.stdout.take().unwrap());
    let result = (|| -> io::Result<()> {
        wait_for(&mut reader, "test> ")?;
        writer.write_all(b"?? create a file\n")?;
        wait_for(&mut reader, "\r\ntest> touch foo.txt\r\ncreated\r\ntest> ")?;
        assert_eq!(fs::read(work.path().join("foo.txt"))?, b"");
        writer.write_all(b"?? write to that file\n")?;
        wait_for(
            &mut reader,
            "\r\ntest> printf bar > foo.txt\r\nwrote\r\ntest> ",
        )?;
        assert_eq!(fs::read(work.path().join("foo.txt"))?, b"bar");
        writer.write_all(b"?? cat the file\n")?;
        wait_for(&mut reader, "\r\ntest> cat foo.txt\r\nbar\r\ntest> ")?;
        writer.write_all(b"history pause\n")?;
        wait_for(&mut reader, "[private] test> ")?;
        writer.write_all(b"? must not be sent\n")?;
        wait_for(
            &mut reader,
            "Shell agent unavailable while history is paused. Use history resume first.\r\n[private] test> ",
        )?;
        writer.write_all(b"history resume\n")?;
        wait_for(&mut reader, "\r\ntest> ")?;
        writer.write_all(b"?? memory cleared\n")?;
        wait_for(&mut reader, "cleared\r\ntest> ")?;
        let saved = fs::read_to_string(work.path().join("history.jsonl"))?;
        let entries = saved
            .lines()
            .map(|line| serde_json::from_str::<(usize, String)>(line).unwrap().1)
            .collect::<Vec<_>>();
        assert_eq!(
            entries,
            [
                "?? create a file",
                "touch foo.txt",
                "?? write to that file",
                "printf bar > foo.txt",
                "?? cat the file",
                "cat foo.txt",
                "?? memory cleared",
            ]
        );
        writer.write_all(b"\x12?? cat the file")?;
        wait_for(
            &mut reader,
            "(reverse-i-search)`?? cat the file': ?? cat the file",
        )?;
        writer.write_all(b"\x07")?;
        wait_for(&mut reader, "test> ")?;
        writer.write_all(b"fc -l 1 2\n")?;
        wait_for(
            &mut reader,
            "1\t?? create a file\r\n2\ttouch foo.txt\r\ntest> ",
        )?;
        writer.write_all(b"?? listing stays local\n")?;
        wait_for(&mut reader, "listing kept local\r\ntest> ")?;
        fs::write(
            work.path().join("verbose-input"),
            "# VERBOSE_FIXTURE\nset +v\n",
        )?;
        writer.write_all(b"set -v; . ./verbose-input\n")?;
        wait_for(&mut reader, "\r\n# VERBOSE_FIXTURE\r\nset +v\r\ntest> ")?;
        writer.write_all(b"?? diagnostics stay local\n")?;
        wait_for(&mut reader, "diagnostics kept local\r\ntest> ")?;

        writer.write_all(b"value=TRACE_FIXTURE\n")?;
        wait_for(&mut reader, "\r\ntest> ")?;
        writer.write_all(b"set -x; : \"$value\"; set +x\n")?;
        wait_for(&mut reader, "\r\n+ : TRACE_FIXTURE\r\n+ set +x\r\ntest> ")?;
        writer.write_all(b"?? diagnostics stay local\n")?;
        wait_for(&mut reader, "diagnostics kept local\r\ntest> ")?;

        writer.write_all(b"history pause\n")?;
        wait_for(&mut reader, "[private] test> ")?;
        writer.write_all(b"set -vx\n")?;
        wait_for(&mut reader, "\r\n[private] test> ")?;
        writer.write_all(b": PRIVATE_FIXTURE\n")?;
        wait_for(
            &mut reader,
            "\r\n: PRIVATE_FIXTURE\r\n+ : PRIVATE_FIXTURE\r\n[private] test> ",
        )?;
        writer.write_all(b"set +vx\n")?;
        wait_for(&mut reader, "\r\n[private] test> ")?;
        writer.write_all(b"history resume\n")?;
        wait_for(&mut reader, "\r\ntest> ")?;
        let saved = fs::read_to_string(work.path().join("history.jsonl"))?;
        assert!(!saved.contains("PRIVATE_FIXTURE"));
        assert!(!saved.contains("+ : TRACE_FIXTURE"));
        assert!(!saved.contains("VERBOSE_FIXTURE"));
        writer.write_all(b"printf 'clean\\n'\n")?;
        wait_for(&mut reader, "\r\nclean\r\ntest> ")?;
        writer.write_all(b"?? clean output returns\n")?;
        wait_for(&mut reader, "clean snapshot received\r\ntest> ")?;
        writer.write_all(b"? How many Rust files are in src/?\n")?;
        let output = wait_for(&mut reader, &format!("test> {COUNT_RUST}"))?;
        assert!(!output.contains(DRAFT_CHATTER), "{output:?}");
        assert!(!output.contains(r#"{"command":"find src"}"#), "{output:?}");
        writer.write_all(b"\x03")?;
        wait_for(&mut reader, "\r\ntest> ")?;

        writer.write_all(b"? Text instead of a draft\n")?;
        let output = wait_for(
            &mut reader,
            "ChatGPT did not return a command draft\r\ntest> ",
        )?;
        assert!(!output.contains(DRAFT_CHATTER), "{output:?}");
        assert!(!output.contains(r#"{"command":"find src"}"#), "{output:?}");

        let hello = work.path().join("hello.sh");
        writer.write_all(b"? Run the command to write hello.sh\n")?;
        wait_for(&mut reader, &format!("test> {WRITE_HELLO}"))?;
        assert!(!hello.exists());
        writer.write_all(b"\n")?;
        wait_for(&mut reader, "\r\ntest> ")?;
        assert_eq!(fs::read_to_string(&hello)?, HELLO_SCRIPT);
        fs::remove_file(&hello)?;

        writer.write_all(b"?? Write hello.sh\n")?;
        wait_for(&mut reader, &format!("\r\ntest> {WRITE_HELLO}\r\ntest> "))?;
        assert_eq!(fs::read_to_string(&hello)?, HELLO_SCRIPT);
        fs::remove_file(&hello)?;

        writer.write_all(format!("?? {WRITE_AND_RUN}\n").as_bytes())?;
        wait_for(&mut reader, "test> chmod +x hello.sh\r\n")?;
        wait_for(&mut reader, "test> ./hello.sh\r\nHello, World!\r\ntest> ")?;
        assert_eq!(fs::read_to_string(&hello)?, HELLO_SCRIPT);
        fs::remove_file(&hello)?;

        writer.write_all(b"?? Create and run hello.sh in one call\n")?;
        wait_for(
            &mut reader,
            &format!(
                "test> {WRITE_HELLO} && chmod +x hello.sh && ./hello.sh\r\nHello, World!\r\ntest> "
            ),
        )?;
        assert_eq!(fs::read_to_string(&hello)?, HELLO_SCRIPT);
        fs::remove_file(&hello)?;

        writer.write_all(b"?? Check list operators\n")?;
        wait_for(&mut reader, "\r\nfallback\r\nnext\r\ntest> ")?;
        assert!(!work.path().join("skipped").exists());

        fs::write(work.path().join("AGENTS.md"), "zledsh\n")?;
        writer.write_all(b"?? Print Found if AGENTS.md contains zledsh\n")?;
        wait_for(&mut reader, "\r\nFound\r\ntest> ")?;
        writer.write_all(b"?? Read from a here-document\n")?;
        wait_for(&mut reader, "\r\nread: payload\r\ntest> ")?;
        writer.write_all(b"?? Read from the terminal\n")?;
        wait_for(&mut reader, "\r\nready\r\n")?;
        writer.write_all(b"keyboard input\n")?;
        wait_for(&mut reader, "\r\nread: keyboard input\r\ntest> ")?;

        use std::os::unix::fs::PermissionsExt;
        let interrupt = work.path().join("interrupt.sh");
        fs::write(&interrupt, "#!/bin/sh\nkill -INT \"$$\"\n")?;
        fs::set_permissions(&interrupt, fs::Permissions::from_mode(0o700))?;
        writer.write_all(b"?? Interrupt a command list\n")?;
        wait_for(&mut reader, "turn cancelled\r\ntest> ")?;
        assert!(!work.path().join("after-interrupt").exists());

        writer.write_all(b"?? Run the script\n")?;
        wait_for(&mut reader, "Which script should I run?\r\ntest> ")?;
        assert!(!hello.exists());
        writer.write_all(b"?? Run a failing command\n")?;
        wait_for(
            &mut reader,
            "test> false\r\nThe command exited with status 1.\r\ntest> ",
        )?;

        for request in ["? Wrong execute tool\n", "?? Wrong draft tool\n"] {
            writer.write_all(request.as_bytes())?;
            wait_for(
                &mut reader,
                "ChatGPT called a shell tool that is not available in this mode\r\ntest> ",
            )?;
            assert!(!hello.exists());
        }
        // A cancelled worker may still be unwinding after the prompt returns.
        writer.write_all(b"? wait\n")?;
        wait_for(&mut reader, "fixture pending\r\n")?;
        writer.write_all(b"\x03")?;
        wait_for(&mut reader, "turn cancelled\r\ntest> ")?;
        assert!(fs::read_to_string(work.path().join("history.jsonl"))?.contains("\"? wait\""));
        writer.write_all(b"exit 0\n")?;
        wait_for(&mut reader, "1 passed")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    assert!(
        child.wait().unwrap().success() && result.is_ok(),
        "{result:?}"
    );
}

fn wait_for(
    reader: &mut io::BufReader<std::process::ChildStdout>,
    expected: &str,
) -> io::Result<String> {
    use std::os::fd::AsRawFd;
    let end = std::time::Instant::now() + Duration::from_secs(5);
    let mut output = Vec::new();
    while !output.ends_with(expected.as_bytes()) {
        let mut poll = libc::pollfd {
            fd: reader.get_ref().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if std::time::Instant::now() >= end
            || (reader.buffer().is_empty() && unsafe { libc::poll(&mut poll, 1, 100) } == -1)
        {
            return Err(io::Error::other(format!(
                "waiting for {expected:?}: {:?}",
                String::from_utf8_lossy(&output)
            )));
        }
        if reader.buffer().is_empty() && poll.revents == 0 {
            continue;
        }
        let mut byte = [0];
        reader.read_exact(&mut byte).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "waiting for {expected:?}: {error}; received {:?}",
                    String::from_utf8_lossy(&output)
                ),
            )
        })?;
        output.push(byte[0]);
        for mode in [b"\x1b[?2004h", b"\x1b[?2004l"] {
            if output.ends_with(mode) {
                output.truncate(output.len() - mode.len());
            }
        }
    }
    Ok(String::from_utf8_lossy(&output).into_owned())
}

fn respond(request: &Value, cancelled: &AtomicBool) -> Result<chatgpt::Reply, chatgpt::Error> {
    let input = request["input"].as_array().unwrap();
    let prompt: Value = input
        .iter()
        .rev()
        .filter_map(|item| item["content"].as_str())
        .find_map(|content| serde_json::from_str(content).ok())
        .unwrap();
    if prompt["question"] == "memory cleared" {
        assert_eq!(input.len(), 1);
    }
    if prompt["question"] == "write to that file" {
        assert_eq!(input[0]["content"], "create a file");
        assert_eq!(input[1]["content"], "created");
    }
    let diagnostic_answer = match prompt["question"].as_str() {
        Some("memory cleared") => Some("cleared"),
        Some("listing stays local") => {
            assert_eq!(prompt["context"]["last_command"], "fc -l 1 2");
            assert!(prompt["context"]["last_output"].is_null());
            Some("listing kept local")
        }
        Some("diagnostics stay local") => {
            assert!(prompt["context"]["last_output"].is_null(), "{prompt}");
            Some("diagnostics kept local")
        }
        Some("clean output returns") => {
            assert_eq!(
                prompt["context"]["last_output"].as_str().unwrap().trim(),
                "clean"
            );
            Some("clean snapshot received")
        }
        _ => None,
    };
    if let Some(answer) = diagnostic_answer {
        return fixture_items(vec![user_reply("answer", answer)], cancelled);
    }
    let question = prompt["question"].as_str().unwrap();
    let tools = request["tools"][0]["tools"].as_array().unwrap();
    assert_eq!(request["tool_choice"], "required");
    let completed = input
        .iter()
        .filter(|item| item["type"] == "function_call_output")
        .count();
    if matches!(
        question,
        WRITE_AND_RUN | "Run a failing command" | "Run the script"
    ) {
        let failed = question == "Run a failing command" && completed != 0;
        let names: Vec<_> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            if failed {
                vec!["reply_to_user"]
            } else {
                vec!["run_shell_command", "reply_to_user"]
            }
        );
        if completed != 0 {
            let result: Value =
                serde_json::from_str(input.last().unwrap()["output"].as_str().unwrap()).unwrap();
            assert_eq!(result["exit_status"], if failed { 1 } else { 0 });
        }
        let item = match (question, completed) {
            (WRITE_AND_RUN, 0) => shell_call("write", WRITE_HELLO, true),
            (WRITE_AND_RUN, 1) => shell_call("chmod", "chmod +x hello.sh", true),
            (WRITE_AND_RUN, 2) => shell_call("execute", "./hello.sh", false),
            ("Run a failing command", 0) => shell_call("fail", "false", false),
            ("Run a failing command", 1) => {
                user_reply("blocked", "The command exited with status 1.")
            }
            ("Run the script", 0) => user_reply("clarification", "Which script should I run?"),
            _ => panic!("unexpected follow-up for {question}"),
        };
        return fixture_items(vec![item], cancelled);
    }
    let chain = match question {
        "Create and run hello.sh in one call" => {
            Some(format!("{WRITE_HELLO} && chmod +x hello.sh && ./hello.sh"))
        }
        "Check list operators" => {
            Some("false && touch skipped; false || echo fallback; echo next".into())
        }
        "Print Found if AGENTS.md contains zledsh" => {
            Some("if grep -q 'zledsh' AGENTS.md; then printf 'Found\\n'; fi".into())
        }
        "Read from a here-document" => {
            Some("read line <<EOF\npayload\nEOF\nprintf 'read: %s\\n' \"$line\"".into())
        }
        "Read from the terminal" => {
            Some("echo ready; read line; printf 'read: %s\\n' \"$line\"".into())
        }
        "Interrupt a command list" => {
            Some("./interrupt.sh || touch after-interrupt; touch after-interrupt".into())
        }
        _ => None,
    };
    if let Some(command) = chain {
        assert_eq!(completed, 0, "unexpected follow-up for {question}");
        return fixture_items(vec![shell_call("chain", &command, false)], cancelled);
    }
    let expected_tool = match question {
        "Run the command to write hello.sh"
        | "How many Rust files are in src/?"
        | "Text instead of a draft"
        | "Wrong execute tool"
        | "wait" => {
            assert_eq!(request["tool_choice"], "required");
            assert_ne!(
                input.last().unwrap()["type"],
                "function_call_output",
                "draft started a follow-up request"
            );
            "prepare_shell_command"
        }
        _ => "run_shell_command",
    };
    assert_eq!(tools[0]["name"], expected_tool);
    if expected_tool == "run_shell_command" {
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[1]["name"], "reply_to_user");
    } else {
        assert_eq!(tools.len(), 1);
    }
    let (command, needs_followup, answer) = match question {
        "Run the command to write hello.sh"
        | "Write hello.sh"
        | "Wrong execute tool"
        | "Wrong draft tool" => (WRITE_HELLO, false, "drafted"),
        "How many Rust files are in src/?" | "Text instead of a draft" => (COUNT_RUST, false, ""),
        "create a file" => ("touch foo.txt", true, "created"),
        "write to that file" => ("printf bar > foo.txt", true, "wrote"),
        "cat the file" => ("cat foo.txt", false, "unexpected recap"),
        "wait" => {
            eprintln!("fixture pending");
            while !cancelled.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Err(chatgpt::Error::Message("fixture cancelled"));
        }
        _ => panic!("unexpected request"),
    };
    let item = if input.last().unwrap()["type"] == "function_call_output" {
        let result: Value =
            serde_json::from_str(input.last().unwrap()["output"].as_str().unwrap()).unwrap();
        assert!(needs_followup);
        assert_eq!(result["exit_status"], 0);
        user_reply("answer", answer)
    } else {
        let name = match question {
            "Wrong execute tool" => "run_shell_command",
            "Wrong draft tool" => "prepare_shell_command",
            _ => expected_tool,
        };
        let arguments = if name == "prepare_shell_command" {
            json!({"command": command})
        } else {
            json!({"command": command, "needs_followup": needs_followup})
        };
        json!({"type":"function_call", "namespace":"shell", "name":name, "call_id":"fixture_call", "arguments":arguments.to_string()})
    };
    let mut output = vec![item];
    if matches!(
        question,
        "How many Rust files are in src/?" | "Text instead of a draft"
    ) {
        let message = json!({"type":"message", "role":"assistant", "content":[{"type":"output_text", "text":format!(r#"{{"command":"find src"}} {DRAFT_CHATTER}"#)}]});
        if question == "Text instead of a draft" {
            output.clear();
        }
        output.insert(0, message);
    }
    fixture_items(output, cancelled)
}

fn shell_call(id: &str, command: &str, needs_followup: bool) -> Value {
    json!({"type":"function_call", "namespace":"shell", "name":"run_shell_command", "call_id":id,
        "arguments":json!({"command":command,"needs_followup":needs_followup}).to_string()})
}

fn user_reply(reason: &str, message: &str) -> Value {
    json!({"type":"function_call", "namespace":"shell", "name":"reply_to_user", "call_id":"reply",
        "arguments":json!({"reason":reason,"message":message}).to_string()})
}

fn fixture_items(
    output: Vec<Value>,
    cancelled: &AtomicBool,
) -> Result<chatgpt::Reply, chatgpt::Error> {
    let event = json!({"type":"response.completed", "response": {"object":"response", "status":"completed", "output":output}});
    chatgpt::Session::fixture_stream(&format!("data: {event}\n\n"), cancelled)
}
