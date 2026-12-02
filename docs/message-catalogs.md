# Customize shell diagnostics

`zledsh` uses the first nonempty value of `LC_ALL`, `LC_MESSAGES`, and `LANG`, or `C` if none is set. For example, `LC_MESSAGES=fr_FR.UTF-8 zledsh -c ./missing` reports a missing command in French if `LC_ALL` does not override it. Built-in French messages cover parameter, syntax, command lookup and execution errors, and common file errors. The heading can be localized even when the detail falls back to English. Other languages fall back to English. Script-supplied text such as `${name:?message}` is not translated, and this locale does not control regular expression matching.

## Override messages with a catalog

To override messages for the selected locale, compile a UTF-8 `gencat` catalog and point `NLSPATH` to it:

```sh
mkdir -p ./catalogs/C
cat > ./catalogs/shell.msg <<'MESSAGES'
$set 1
1 shell error: {detail}
2 no such command
MESSAGES
gencat ./catalogs/C/zledsh.cat ./catalogs/shell.msg
LC_ALL=C NLSPATH="$PWD/catalogs/%L/%N.cat" zledsh -c './missing'
# shell error: ./missing: no such command
```

The shell searches colon-separated templates from left to right and uses the first valid catalog. `%N` is the catalog name, `%L` the selected locale, `%l` its language, `%t` its territory, `%c` its codeset, and `%%` a literal percent. A missing locale component expands to an empty string; an empty path element means `%N` in the current directory. Unset `NLSPATH` to restore built-in messages. If the chosen catalog does not define a usable message, the shell uses its built-in French or English fallback for that message, rather than merging subsequent catalogs. Catalog overrides are ignored in privileged launches.

## Message IDs

Use set 1 in `zledsh` for shell diagnostics:

- `1`: overall diagnostic template, including `{detail}` once.
- `2`–`3`: command not found; cannot execute.
- `4`–`7`: parameter unset; unset or null; read-only variable; cannot assign to parameter.
- `8`: syntax diagnostic template, including `{detail}` once.
- `9`–`14`: file or directory missing; permission denied; file already exists; not a directory; is a directory; bad file descriptor.

For a native utility, use `zledsh-utility` (for example, `zledsh-cd`) and message `1` in set 1 to format that utility's diagnostic. The template takes the original `{detail}` once; it does not translate each individual builtin error. If it is missing, `zledsh` uses the shell diagnostic template or the built-in heading. Catalog text is not a `printf` format or shell source. Diagnostics stay on the same descriptor and retain their exit statuses. Script-supplied diagnostic text is carried through unchanged.

## POSIX audit scope

The [Issue 8 `sh` page](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_08) and [Shell Command Language](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_05_03) describe `NLSPATH`. Lookup follows the catalog templates in [XBD §8.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap08.html#tag_08_02).

The utility-by-utility audit verified the `NLSPATH` clauses of `alias`, `bg`, `cd`, `command`, `fc`, `fg`, `getopts`, `hash`, `jobs`, `kill`, `pwd`, `read`, `type`, `ulimit`, `umask`, `unalias`, and `wait`. `true`, `false`, and `times` do not have individual `NLSPATH` clauses. Special built-ins use the shared shell diagnostic catalog. External utilities invoked by path, such as `/usr/bin/printf`, select their own messages; no external utility catalogs or gettext `.mo` objects are read by `zledsh`.

The reader supports the GNU and macOS `gencat` formats with UTF-8 text. It skips invalid files, non-regular files, and catalogs larger than 16 MiB. The IDs and catalog names above are `zledsh`-specific, not a portable translation interface for other shells.
