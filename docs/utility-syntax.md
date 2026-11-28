# Shell utility option syntax

This audit covers zledsh’s invocation and native POSIX-named utilities, not external programs found on `PATH`. It uses [XBD 12.1–12.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap12.html), the [XCU utility defaults](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_04), and each utility’s own synopsis and exceptions.

Put options before operands. For portable scripts, pass mandatory option-arguments separately, as in `read -r -d : value`; zledsh also accepts attached arguments such as `read -rd: value`. In a group of options, the first option that takes an argument consumes the rest of that group (or the next argument if there is no suffix). So `read -dr value` uses `r` as the delimiter, not as a second flag. `--` ends option processing when it is not an option-argument. It does not remove a later `--` from the operands.

## Invocation and special builtins

- **`sh` invocation:** Group option letters that do not take arguments. Named `-o` and `+o` options accept separate and attached names, including at the end of a group. Apply repeated named settings in argument order. `-` as the first operand is ignored; `-c` selects a command-string operand, not an attached option-argument. `-s` selects standard input. The `+` forms reverse the corresponding `set` options.
- **`.` and `exec`:** No options; precede an option-shaped filename or utility name with `--`. The dot utility is exempt from the name rules in Guidelines 1 and 2. A lone `-` is a filename for dot, not standard input.
- **`export` and `readonly`:** `-p` lists declarations instead of taking declaration operands. `--` can follow `-p` or precede operands.
- **`set`:** `-` and `+` set and clear options, respectively. Group flags, with `o` last if it consumes a name. Bare `-o` and `+o` have documented listing forms; bare `set` lists variables and `set --` clears positional parameters.
- **`trap`:** `-p` lists actions. A lone `-` as an action resets the listed conditions, as does the unsigned-numeric first-operand form; neither is an option group.
- **`unset`:** `-f` selects functions and `-v` selects variables. Use one form in portable scripts.
- **`:`, `break`, `continue`, `eval`, `exit`, `return`, `shift`, and `times`:** The ordinary no-options `--` rule does not apply to these special builtins. In particular, `:` ignores `--` along with its other operands and `eval` includes it in the string it evaluates. See [special builtin contracts](special-builtins.md).

## Other native utilities

- **`cd` and `pwd`:** `-L` and `-P` may be separate or grouped; the last applies. `cd -e` affects the physical case. `cd -` names the previous directory; `cd -- -name` names a directory starting with a hyphen. `pwd` takes no operands but accepts the guideline delimiter after options.
- **`command`:** `-p` can be grouped with `-v` or `-V`. Use only one query form. Options after the command name belong to the invoked utility, not to `command`.
- **`getopts`:** Guidelines 3–10 apply to the argument list it scans. It accepts grouped flags, consumes mandatory arguments from a suffix or the next parameter, and stops at an operand or `--`. A separate leading `--` before `optstring` belongs to the `getopts` invocation, not the parameter list being scanned.
- **`hash` and `unalias`:** `-r` and `-a`, respectively, are reset forms with no operands. `hash -r --` and `unalias -a --` also work. A preceding `--` instead treats following tokens as names.
- **`kill`:** Use `-s NAME` or `-sNAME` to select a signal, and `-l` to list names. The XSI `-signal_name` and `-signal_number` spellings are exceptions to the single-character rule. A complete XSI spelling such as `-stop` takes priority over interpreting its `s` as `-s`. Use `--` before a negative process-group operand.
- **`read`:** `-r` can precede `-d` in a group or follow it as a separate option. A one-byte delimiter can be attached; an empty delimiter must be supplied separately (`-d ''`). A delimiter of `-` is data, not an option.
- **`umask`:** `-S` selects symbolic output. Without it, the default output can be supplied back as a mask operand. `--` ends options before a mask, including a symbolic mask beginning with `-`.
- **`ulimit` (`-t` is XSI):** Use separate flags: zledsh rejects grouped letters such as `-fH`. Use one resource per invocation, or `-a` without a resource or limit operand. `-H` and `-S` can appear before or after the resource flag. Without either, a query reports the soft limit and a setting changes both limits. The limit operand is a decimal integer or `unlimited`; `--` may precede it. For compatibility, zledsh treats repeated flags as idempotent, selects the last resource if several are given, and treats combined `-H -S` like the default selection. Do not rely on those combinations in portable scripts.
- **`fc` and `jobs` (UP):** `fc` supports listing with `-l`, including grouped `-n` and `-r`; use `-e editor` to edit before replay or `-s` to replay without an editor. `jobs` accepts either `-l` or `-p`, followed by optional job IDs. Both accept `--` before operands.
- **`alias`, `bg`, `fg`, `printf`, `type` (XSI), and `wait`:** No portable option forms, but they accept operands and therefore discard a leading `--` under the XCU default. For example, `printf -- --` prints `--`. zledsh’s extended `wait -n` also accepts a delimiter before optional selectors. `true` and `false` have neither standard options nor operands.

Do not rely on repeating an option with no argument unless the utility specifies the result. XBD 12.1 leaves that repetition undefined by default; the `cd`/`pwd` last-mode rule and ordered named shell-option assignments are distinct cases. Extra zledsh-only utilities and options are not POSIX syntax contracts.
