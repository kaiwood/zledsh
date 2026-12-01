# Use the assistant

With the built-in ChatGPT assistant, use `?` to draft a command for review and `??` to run a command immediately or ask for a direct answer. Use `--filter` to transform text in a pipeline without running the result.

At a `?` or `??` prompt, Tab uses the [same completion rules as a shell command](interactive-shell.md#edit-and-complete-a-command). Try `? summarize docs/assi` and press Tab to complete the filename. Or type `? compare docs/*.md` and press Tab to insert the matching paths. You can review or edit the list before sending it. Pressing Enter without expanding the pattern sends it literally.

## Sign in with ChatGPT

On Linux, browser sign-in requires `xdg-open` and a desktop browser. The first time, start `zledsh --chatgpt`, then continue in your browser with a ChatGPT account eligible for plan usage. Back at the `zledsh` prompt, try `? Print Hello, World!`. No API key, Codex CLI, or local provider executable is needed. This uses [OpenAI’s Sign in with ChatGPT flow](https://developers.openai.com/siwc/token-sharing-open-source/sign-in) and the [Responses API for ChatGPT plan usage](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference).

By default `zledsh` selects the first listed model in the account’s catalog and uses that model’s default reasoning effort. To override either, add `~/.zledsh/chatgpt.json` and restart `zledsh`:

```json
{
  "model": "your-model-slug",
  "reasoning_effort": "medium"
}
```

Use a model slug listed for your account. Omit either setting to keep its default. [Reasoning effort](https://developers.openai.com/api/docs/guides/reasoning) can be `none`, `minimal`, `low`, `medium`, `high`, or `xhigh`, depending on what your model supports. `ZLEDSH_CHATGPT_MODEL` and `ZLEDSH_CHATGPT_REASONING_EFFORT` override the corresponding file settings. For example, run `ZLEDSH_CHATGPT_REASONING_EFFORT=high zledsh`. `--chatgpt` takes precedence over a configured local provider. The JSON file does not depend on `.zledshrc` parsing.

Try `? which directory are we in?` or `? how many directories are here?`. ChatGPT gets the current working directory and a count from filesystem metadata; it doesn't have to guess from `ls`. The count excludes hidden directories and symlinks.

### Draft a command or let it run

- `? Write a Hello World shell script to hello.sh` puts a command in the editable prompt. The file isn’t created until you press Enter. Use `?` whenever you want to review the command first, even if your request says “run.”
- `?? Write a Hello World shell script to hello.sh` lets ChatGPT create it in the active shell. `zledsh` prints each command before running it. There’s no separate confirmation: commands run with your shell’s permissions and are not sandboxed.

Execution uses normal `zledsh` syntax and permissions, including conditionals, pipelines, functions, background jobs, and programs that read from the terminal. Use `?` instead if you want to inspect a command before running it. The assistant can also use separate calls when it needs to inspect a result before choosing the next step. Commands have no time limit; press Ctrl+C to interrupt the foreground command. A successful command ends the turn without a recap by default. The agent can request a follow-up when it needs another step or has information to add. It can also answer, ask for clarification, or explain a blocker without running anything. If an execution call returns a nonzero status, the agent can explain the failure but cannot make another execution call in that turn.

For a question like `? How many Rust files are in src/?`, the assistant fills the prompt with a command that counts them, without printing an explanation. Press Enter to run it. Use `??` instead to let the assistant check the shell or answer directly if no command is needed.

### What ChatGPT receives

Each request also sends your question, up to 128 visible directory names, and the most recent command, exit status, and a bounded snapshot of its terminal output. Terminal output from agent commands can also be sent back to ChatGPT. Output is omitted if you type during the command, if it uses terminal controls such as an alternate screen, or if it exceeds 32 KB. Redirected output, shell history, and terminal input are not sent.

ChatGPT also gets the last four completed questions and replies in this shell, limited to 4 KiB each. This follow-up context stays in memory and does not include old tool transcripts.

Use `history pause` before handling sensitive data. It clears the follow-up context and last-command snapshot and blocks requests until `history resume`. The live directory is shared again after you resume. Ctrl+C discards a pending answer and returns to the prompt.

### Reuse or remove a saved sign-in

Later sessions can start with plain `zledsh`: if no local provider is configured, the first assistant prompt uses the saved ChatGPT account. `zledsh --chatgpt` also reuses the saved account and only opens a browser when sign-in is needed. `zledsh` refreshes access before expiry. Access and refresh tokens are in `~/.zledsh/chatgpt-session`, an owner-only (`0600`) file, separate from shell config and history. It is not encrypted; do not share it. The installation identifier is in `~/.zledsh/chatgpt-host`. `zledsh` creates `~/.zledsh` with mode `0700`. This preview supports one saved account. Quit other `zledsh` sessions, then run `zledsh --chatgpt-sign-out` to remove saved local sessions without changing model settings or moving legacy files. This does not revoke the grant; use your ChatGPT settings for revocation.

## Use a local provider

The experimental `?` prompt is available in interactive `zledsh` with the line editor enabled. Set `ZLEDSH_ASSISTANT_EXEC` to the absolute path of a trusted local provider executable. It receives a JSON object with `instruction` and `context` (`cwd`, `last_command`, `exit_status`, and `last_output`) on stdin and returns a JSON object with optional `answer`, `directory`, and `draft` strings. It does not receive shell history or terminal input. The optional directory changes the live shell’s cwd; a draft is placed in the editor and only runs if you submit it. Ctrl+C cancels the turn, and private mode blocks requests. `??` is not supported with a local provider.

## Transform text in a pipeline

```sh
printf '%s\n' '1 2 3' | zledsh --filter 'reverse the list'
# 3 2 1
```

`--filter` reads all of stdin through EOF and sends it in one request. Input must be UTF-8 and at most 64 KiB; larger input is rejected, not truncated. Quote the instruction as one argument (up to 8192 bytes). On success, stdout contains only the result, with no newline added by `zledsh`. Errors go to stderr and return a nonzero status.

Filter mode uses the exported `ZLEDSH_ASSISTANT_EXEC` if set, or your saved ChatGPT session otherwise. Use `zledsh --chatgpt --filter 'instruction'` to force ChatGPT. If sign-in is needed, the pipeline fails without opening a browser; run `zledsh --chatgpt` separately to sign in. Filter mode does not load startup files, send shell history or command context, or execute anything returned by the provider. With ChatGPT, your instruction and input are sent to OpenAI; only pipe in data you intend to share.

A local provider must support filter requests: it receives `{"mode":"filter","instruction":"reverse the list","context":{"input":"1 2 3\n"}}` and returns an `answer` string, for example `{"answer":"3 2 1\n"}`. An empty answer is valid. `directory` and `draft` are ignored. The interactive `?` protocol is unchanged.
