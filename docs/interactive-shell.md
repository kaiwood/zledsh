# Use zledsh interactively

Run `zledsh` from a terminal to open a prompt. Start with `~/.zledshrc` if you want to set a prompt, define aliases, or enable persistent history.

## Configure startup

Interactive sessions load `~/.kward/zledshrc`, then `~/.zledshrc`, then the file named by `ENV` in the launch environment, if set. The rc paths use the launch environment’s `HOME`. `ENV` allows parameter expansion, not command substitution. Startup files are skipped if the real and effective user IDs or the real and effective group IDs differ.

Use `zledsh -i` to force interactive mode even on a pipe. See [invocation](scripting.md#run-a-script) for terminal detection and syntax-error recovery.

### Set up rbenv

Startup files support `if`, `elif`, `else`, and `fi`, including nested branches. For example, add rbenv shims to `PATH` only when rbenv is installed:

```sh
if command -v rbenv >/dev/null 2>&1; then
  export PATH="${RBENV_ROOT:-$HOME/.rbenv}/shims:$PATH"
fi
```

For `rbenv shell` and Tab completion, use `eval "$(rbenv init - bash)"` instead of the `export PATH` line. The generated bootstrap and completion script from rbenv 1.3.2 run natively in `zledsh`. Try typing `rbenv shell sys` and pressing Tab.

## Customize the prompt

Try `PROMPT='%~ [%?] %# '` for a Zsh-style prompt with the current path and last exit status. `%~` uses the current `HOME` to abbreviate the path.

Without `PROMPT`, the primary prompt uses `PS1` (default `$ ` for all users, including root), and continuation input uses `PS2` (default `> `). Prompts go to stderr. `PS1` and `PS2` allow parameter expansion, not command substitution. In `PS1`, parameter expansion runs first, then `!` becomes the next history number and `!!` becomes a literal `!`. The shell refreshes shared history before drawing a primary prompt.

To show the Git branch in your prompt, add this to `~/.zledshrc`:

```sh
set -o promptsubst
git_branch() { git branch --show-current 2>/dev/null; }
PROMPT='%n@%m %~ ‹$(git_branch)› %# '
```

If you already define `git_branch` and set `PROMPT`, just add `set -o promptsubst`. Keep the prompt assignment single-quoted so `$(git_branch)` runs when the prompt is drawn, not when it is assigned. This option enables parameter, arithmetic, and command expansion in `PROMPT` only. It is off by default: enable it only for a trusted prompt, since the commands run with your permissions.

For a multiline `PROMPT`, put a real newline inside the single-quoted assignment, or concatenate `$'\n'` with the quoted template. A plain `\n` inside single quotes stays literal. Prompt helpers can use `print -n` to omit the trailing newline. `print` supports `-n`, `-r` (no escape processing), `--`, and common escapes such as `\n` and `\t`; other zsh options such as `-P` are not supported.

With a multiline prompt, the line editor keeps the header in place while you edit the command. Press Ctrl+L to clear the screen and redraw the whole prompt.

## Edit and complete a command

- Use **Ctrl+R** to search history backward by substring or **Ctrl+S** to search forward. Matches update in place, even when they wrap. Repeat the key to step through matches; use **Enter** to run the match, or **Ctrl+G** to return to your draft. Up and Down recall commands by prefix; **Ctrl+P/N** step through all entries.
- Use **Alt+B / Alt+F** to move by word, or Left/Right, Home/End, and **Ctrl+A / Ctrl+E** to move the cursor. **Delete** removes the character under the cursor. **Ctrl+L** clears the screen without discarding the draft.
- **Ctrl+W** cuts the previous word, **Ctrl+U** cuts to the start of the draft, and **Ctrl+K** cuts to the end of the current line. **Ctrl+Y** pastes the most recent cut. **Alt+D** cuts forward by a word and **Alt+Backspace** cuts backward. After yanking, **Alt+Y** replaces the pasted text with the next saved cut. Consecutive cuts are combined in order.
- **Tab** completes simple command names or paths, including `~/` paths and paths with spaces typed using quotes or backslashes. If several matches are possible, the first Tab fills in their shared prefix and shows a grid below the draft. Press **Tab** again to highlight the next match or **Shift+Tab** to go back. The grid closes when you resume editing or press Enter.
- **Tab** after a filename pattern in a simple command, such as `ls *.md`, replaces the pattern with all matching paths without running the command. Use `ls **/*.md` for a recursive search. This works even when `globstar` is off; pressing Enter without expanding first still follows the `globstar` setting. Unmatched patterns stay unchanged, and `set -f` disables this expansion.
- **Alt+.** inserts the last argument of the most recent simple command, with its original quoting. It does not run the draft and is disabled in private mode.
- **Ctrl+X Ctrl+E** opens the draft in `VISUAL`, `EDITOR`, or `vi` (an executable name or path, not a shell command). Saving returns the text to the prompt without running it. A failed or interrupted editor keeps the original draft. Private drafts never go to the external editor.
- Bracketed paste keeps line breaks visible and lets you edit the pasted text before pressing **Enter** to run it. **Ctrl+_** undoes edits to the current draft, including a paste; undo does not carry across prompts or recalled history entries.

The UTF-8 editor needs a terminal. `TERM=dumb` and non-UTF-8 source locales use canonical terminal input instead; see [source encoding](shell-bytes.md#choose-a-source-encoding).

### Use vi keys

Use `set -o vi` for modal command-line editing. Type in insert mode, press **Esc** for command mode, and press **Enter** in either mode to run the line. The next prompt starts in insert mode. `set +o vi` restores the standard editor.

- Move with `h`, `l`, `w`, `b`, `0`, or `$`; use `f` followed by a character to find it. Try `3x` to cut three characters, `p` to put them back, `u` to undo, or `.` to repeat an edit.
- Use `k` and `j` to browse history without losing your draft. `/pattern` searches backward and `?pattern` searches forward; `^` anchors the match at the start of the line. Use `n` or `N` to repeat the search. Use `v` to open the current line in `vi`, or `12v` to open history entry 12; saving and exiting runs the edited commands.
- Use `=` to display shell word expansions without changing the draft. It can run command substitutions in the selected word. Use `\` to complete the common pathname prefix or `*` to insert all pathname matches; these two keys do not run command substitutions. Use `#` to save the draft as a comment without executing it. A shell alias named `_a` can supply editing keystrokes for `@a`.

Insert mode uses the terminal's configured erase, kill, interrupt, and EOF characters. Use **Ctrl-V** to quote the next input byte. Private mode disables history navigation and external editing and does not retain vi save or repeat state between lines.

### Add completions

The completion subset supports indexed array literals, `"${name[@]}"`, `"${name[index]}"`, and `unset 'name[0]'`. Register a trusted callback with `complete -F function command`. On simple drafts, it receives decoded literal words (including quotes and escapes) in `COMP_WORDS` with the cursor index in `COMP_CWORD` and returns candidates in `COMPREPLY`. `compgen -W wordlist -- prefix` matches a whitespace-separated list. A callback can run local commands, but runs in a separate, time-limited shell so its changes to shell variables and cwd do not carry back to the prompt.

## Save, recall, or pause history

History stays in memory unless you set `HISTFILE` before history is first used (normally before the first prompt), for example with `export HISTFILE="$HOME/.zledsh_history"` in `~/.zledshrc`. The shell keeps the initial history path and size for the session; it does not create `~/.sh_history` by default. `HISTSIZE` defaults to 512. Sessions sharing a file serialize updates, keep stable command numbers without optional wrapping, and preserve the original command bytes. Submitted `?` requests and commands run by the agent are separate history entries, in order. Prepared drafts are only recorded if you submit them. Unsafe history files are left untouched. Use `history pause` before entering sensitive text and `history resume` afterward. Pausing clears saved cuts and disables search, saving cuts, and yanking. It does not erase earlier history or hide input from terminal scrollback.

`set -o nolog` (or `zledsh -o nolog`) enables an obsolescent compatibility option; `set +o nolog` or `zledsh +o nolog` turns it off. The shell reports the setting but does not change history recording: function definitions are still recorded. Use `history pause`, not `nolog`, to pause history.

Use `history` to list recent commands, `history -n` to omit entry numbers, or `history -r -3 -1` to list a range in reverse order. It uses the same history and listing options as `fc -l`; use `history -m 'git *'` to filter by a shell pattern. Use `history -iD` to show ISO dates and elapsed times, `history -t '%H:%M'` for a custom `strftime` format, `-I` to show entries recorded in this session, or `-L` to also include entries present at startup. Timestamps and durations are kept in memory; older entries read from disk have no timing information. The exact prompt shortcuts `history pause`, `history resume`, and `history status` still control private mode.

Use `fc -l` to list the last 16 entries, `fc -lnr` to omit numbers and reverse the order, or `fc -l -3 -1` for a range. Use `fc` to edit and replay the previous entry, `fc -e vi 12` to choose an editor, or `fc -s old=new -1` to replay with a substitution. The default editor comes from parameter-expanded `FCEDIT`; when unset or empty it is `ed` on `PATH`. An edited range is passed to the editor as one file. Replay runs in the current shell with the assignments and redirections supplied to `fc`, and records each replayed command unit instead of recording the invocation. A failed editor does not replay or record the edited commands. `fc` is unavailable in pipeline or substitution workers, private mode, and agent commands; its output is excluded from agent snapshots.

Use `fc -W file` to write a history snapshot, `fc -A file` to append, or `fc -R file` to import. These commands use zledsh’s private JSONL history format, not zsh’s text format. Use `fc -p` for a fresh in-memory list, `fc -p file 100` for a separate file-backed list, and `fc -P` to restore the previous list. Function-scoped automatic popping and incremental file-operation flags are not supported. Private mode blocks these operations.

To pass the `?` and `history` shortcuts through to normal shell parsing instead, see [`plainprompt`](shell-limits-and-extensions.md#run-portable-scripts-without-prompt-shortcuts).

## Keep the session open on Ctrl+D

Use `set -o ignoreeof` to keep an interactive terminal session open when you press Ctrl+D at an empty prompt. Leave with `exit`, or restore the default with `set +o ignoreeof`. A closed input pipe or disconnected terminal still ends the session.

## Get mailbox notifications

For local mailbox notifications, set `MAIL` to a file or `MAILPATH` to a colon-separated list. A set `MAILPATH` overrides `MAIL`. Each entry can use `path%message` (write `\%` for a literal percent in the path); messages allow parameter expansion. The shell checks before primary prompts, every 600 seconds by default or at each primary prompt with `MAILCHECK=0`. It reports creation or modification after the first observation.

For foreground and background commands, see [job control](shell-signals.md).
