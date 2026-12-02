use super::*;

#[test]
fn cd_updates_home_and_previous_directory_and_prints_only_the_return_path() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let child = root.join("child");
    fs::create_dir(&child).unwrap();
    check(
        &root,
        r#"cd child; printf '%s:%s\n' "$PWD" "$OLDPWD"
cd; printf '%s:%s\n' "$PWD" "$OLDPWD"
cd -; printf '%s:%s\n' "$PWD" "$OLDPWD""#,
        &format!(
            "{child}:{root}\n{root}:{child}\n{child}\n{child}:{root}\n",
            child = child.display(),
            root = root.display()
        ),
    );
}

#[test]
fn command_bypasses_a_function_and_leaves_the_definition_intact() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "printf() { /usr/bin/printf function; }; command printf utility; printf ignored",
        "utilityfunction",
    );
}

#[test]
fn base_ulimit_queries_match_kernel_units_and_all_lists_the_resources() {
    let home = tempfile::tempdir().unwrap();
    let resources = [
        ('c', libc::RLIMIT_CORE, 512),
        ('d', libc::RLIMIT_DATA, 1024),
        ('f', libc::RLIMIT_FSIZE, 512),
        ('n', libc::RLIMIT_NOFILE, 1),
        ('s', libc::RLIMIT_STACK, 1024),
        ('v', libc::RLIMIT_AS, 1024),
    ];
    let mut source = String::new();
    let mut expected = String::new();
    let mut soft_values = Vec::new();
    for (flag, resource, unit) in resources {
        let mut value = std::mem::MaybeUninit::<libc::rlimit>::uninit();
        // SAFETY: getrlimit initializes the buffer on success.
        assert_eq!(unsafe { libc::getrlimit(resource, value.as_mut_ptr()) }, 0);
        let value = unsafe { value.assume_init() };
        for (mode, raw) in [('S', value.rlim_cur), ('H', value.rlim_max)] {
            source.push_str(&format!("ulimit -{flag} -{mode}\n"));
            let value = if raw == libc::RLIM_INFINITY {
                "unlimited".to_owned()
            } else {
                (raw / unit).to_string()
            };
            expected.push_str(&format!("{value}\n"));
            if mode == 'S' {
                soft_values.push((flag, unit, value));
            }
        }
    }
    check(home.path(), &source, &expected);
    let output = shell(home.path())
        .args(["-c", "ulimit -a"])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let text = String::from_utf8(output.stdout).unwrap();
    for (flag, unit, value) in soft_values {
        assert!(
            text.lines()
                .any(|line| line.ends_with(&format!("({unit}-unit, -{flag}) {value}"))),
            "{text}"
        );
    }
}

#[test]
fn ulimit_option_matrix_distinguishes_portable_forms_and_local_choices() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set -e
ulimit -S -c 0
ulimit -f 64
ulimit -f -S -- 032
printf 'soft:%s:%s\n' "$(ulimit -S -f)" "$(ulimit -f -S -S)"
printf 'hard:%s:%s\n' "$(ulimit -H -f)" "$(ulimit -f -H -H)"
# The synopsis does not require support for combined selectors. Check zledsh's policy.
printf 'both:%s:%s\n' "$(ulimit -H -f -S)" "$(ulimit -S -f -H)"
printf 'resource:%s:%s:%s\n' "$(ulimit -c -f)" "$(ulimit -f -c)" "$(ulimit -f -f)"
ulimit -S -f -c 0
printf 'unchanged-file:%s\n' "$(ulimit -f)"
ulimit -H -S -f -- 16
printf 'both-set:%s:%s\n' "$(ulimit -S -f)" "$(ulimit -H -f)"
"#,
        "soft:32:32\nhard:64:64\nboth:32:32\nresource:32:0:32\nunchanged-file:32\nboth-set:16:16\n",
    );

    for (arguments, diagnostic) in [
        ("-fH", "unsupported option: -fH"),
        ("-a -f", "expected one resource limit or -a"),
        ("-a -- 16", "expected one resource limit or -a"),
        ("-f 16 -S", "expected one resource limit or -a"),
        ("-f -- -1", "invalid limit"),
    ] {
        let out = shell(home.path())
            .args(["-c", &format!("ulimit {arguments}")])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{arguments}: {out:?}");
        assert!(out.stdout.is_empty(), "{arguments}: {out:?}");
        assert_eq!(
            out.stderr,
            format!("zledsh: ulimit: {diagnostic}\n").as_bytes()
        );
    }
}

#[test]
fn ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            "ulimit -- 64; ulimit; ulimit -H -f; ulimit -S -f 65; printf 'failed:%s\\n' \"$?\"; ulimit -f; ulimit -H -f",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"64\n64\nfailed:1\n64\n64\n");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert_eq!(diagnostic.lines().count(), 1, "{diagnostic}");
    assert!(diagnostic.starts_with("zledsh: ulimit:"), "{diagnostic}");
}

#[test]
fn umask_numeric_and_symbolic_query_can_restore_the_permissions() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"umask 027; umask
saved=$(umask -S); printf '%s\n' "$saved"
umask u-r,g+w,o+r; umask
umask "$saved"; umask"#,
        "0027\nu=rwx,g=rx,o=\n0403\n0027\n",
    );
}

#[test]
fn noninteractive_background_stdin_defaults_to_null_unless_redirected() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("input"), b"explicit\n").unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"(/bin/cat; :) > implicit &
(/bin/cat; :) < input > explicit &
wait
/bin/cat implicit explicit
"#,
        ])
        .stdin(fs::File::open(home.path().join("input")).unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(output.stdout, b"explicit\n");
    assert_eq!(fs::read(home.path().join("implicit")).unwrap(), b"");
}

#[test]
fn dot_returns_last_status_and_empty_file_returns_zero() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("empty"), "").unwrap();
    fs::write(home.path().join("status"), "value=loaded; (exit 19)\n").unwrap();
    check(
        home.path(),
        r#"PATH=.:/usr/bin
false; . empty; printf 'empty:%s\n' "$?"
. ./status; printf 'relative:%s:%s\n' "$?" "$value"
. "$PWD/status"; printf 'absolute:%s\n' "$?""#,
        "empty:0\nrelative:19:loaded\nabsolute:19\n",
    );
}

#[test]
fn readonly_and_export_replay_respect_existing_destination_values() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "readonly fixed=saved omitted; readonly -p > ro; export exposed=saved absent; export -p > ex",
        "",
    );
    check(
        home.path(),
        r#". ./ro; printf '%s:%s\n' "$fixed" "${omitted-unset}""#,
        "saved:unset\n",
    );
    check(
        home.path(),
        r#"absent=intervening; . ./ex; /usr/bin/printenv absent"#,
        "intervening\n",
    );
    for (listing, name) in [("ro", "fixed"), ("ex", "exposed")] {
        let source = format!(
            "readonly {name}=destination; ( . ./{listing} ); printf '%s:%s' \"$?\" \"${name}\""
        );
        let out = shell(home.path()).args(["-c", &source]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"2:destination");
        assert!(String::from_utf8_lossy(&out.stderr).contains("read-only variable"));
    }
}

#[test]
fn cd_rejects_empty_targets_and_missing_default_variables_without_moving() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            r#"unset HOME OLDPWD
cd || printf 'missing-home\n'
cd - || printf 'missing-oldpwd\n'
HOME=; cd || printf 'empty-home\n'
cd '' || printf 'empty-operand\n'
printf '%s\n' "$PWD""#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "missing-home\nmissing-oldpwd\nempty-home\nempty-operand\n{}\n",
            home.path().canonicalize().unwrap().display()
        )
    );
    assert_eq!(String::from_utf8_lossy(&out.stderr).lines().count(), 4);
}

#[test]
fn ulimit_unlimited_and_boundaries_follow_the_inherited_hard_limit() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            r#"hard=$(ulimit -H -f)
if [ "$hard" = unlimited ]; then ulimit -S -f unlimited || exit 98; ulimit -S -f; fi
ulimit -S -f 18446744073709551616 2>/dev/null; printf 'overflow:%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert!(
        [b"overflow:1\n".as_slice(), b"unlimited\noverflow:1\n"].contains(&out.stdout.as_slice())
    );
}

#[test]
fn pathname_trailing_slash_requires_a_directory_and_double_star_is_not_recursive() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("tree/one/two")).unwrap();
    fs::write(home.path().join("tree/leaf"), "").unwrap();
    fs::write(home.path().join("tree/one/near"), "").unwrap();
    fs::write(home.path().join("tree/one/two/far"), "").unwrap();
    check(
        home.path(),
        "printf '<%s>\\n' tree/*/ tree/**/near tree/**/far",
        "<tree/one/>\n<tree/one/near>\n<tree/**/far>\n",
    );
}

#[test]
fn type_describes_names_and_reports_misses_without_skipping_later_operands() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args(["-c", "alias demo='printf no'; f() { :; }\ntype -- demo if f : printf missing_type_test /bin/cat"])
        .output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"demo is an alias for 'printf no'\nif is a reserved word\nf is a shell function\n: is a special builtin\nprintf is a shell builtin\n/bin/cat is /bin/cat\n");
    assert_eq!(
        output.stderr,
        b"zledsh: type: missing_type_test: not found\n"
    );
}

#[test]
fn xsi_ulimit_cpu_time_uses_seconds_and_respects_soft_and_hard_selection() {
    use std::os::unix::process::CommandExt;

    let home = tempfile::tempdir().unwrap();
    let mut command = shell(home.path());
    // Isolate the fixture's limits to zledsh and its descendants.
    unsafe {
        command.pre_exec(|| {
            let limits = libc::rlimit {
                rlim_cur: 60,
                rlim_max: 120,
            };
            if libc::setrlimit(libc::RLIMIT_CPU, &limits) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    let output = command
        .args([
            "-c",
            r#"ulimit -t
ulimit -t -H
ulimit -S -t -- 30 || exit 90
ulimit -S -S -t
ulimit -H -t 90 || exit 91
ulimit -S -t
ulimit -H -t
ulimit -t 45 || exit 92
(ulimit -t; ulimit -H -t)
case "$(ulimit -a)" in
    *'CPU time (1-unit, -t) 45'*) : ;;
    *) exit 93 ;;
esac"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"60\n120\n30\n30\n90\n45\n45\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn consequences_of_shell_errors_by_utility_class_and_mode() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("directory")).unwrap();
    let cases = [
        ("syntax", ")", true, true),
        ("special utility", "shift 1", true, false),
        ("special via command", "command shift 1", false, false),
        ("dot read error", ". ./directory", true, false),
        (
            "dot read via command",
            "command . ./directory",
            false,
            false,
        ),
        ("other utility", "cd ./missing", false, false),
        ("special redirection", ": < ./missing", true, true),
        (
            "compound redirection",
            "{ printf wrong; } < ./missing",
            false,
            true,
        ),
        (
            "function redirection",
            "f() { printf wrong; } < ./missing; f",
            false,
            true,
        ),
        ("other redirection", "printf wrong < ./missing", false, true),
        (
            "assignment",
            "readonly fixed=original; fixed=new printf wrong",
            true,
            true,
        ),
        (
            "expansion",
            "unset missing; printf '%s' \"${missing:?required}\"",
            true,
            true,
        ),
        ("command not found", "./missing", false, true),
    ];
    for (label, failure, batch_exits, shell_diagnostic) in cases {
        let source = format!("{failure}\nprintf 'continued:%s\\n' \"$?\"\n");
        let path = home.path().join("commands");
        fs::write(&path, &source).unwrap();
        for (args, interactive) in [
            (["-c", source.as_str()].as_slice(), false),
            (["-ic", source.as_str()].as_slice(), true),
            (["-s"].as_slice(), false),
            (["-is"].as_slice(), true),
            (["./commands"].as_slice(), false),
            (["-i", "./commands"].as_slice(), true),
        ] {
            let out = shell(home.path())
                .env("PS1", "")
                .env("PS2", "")
                .args(args)
                .stdin(fs::File::open(&path).unwrap())
                .output()
                .unwrap();
            let context = format!("{label} {args:?}: {out:?}");
            if !interactive && batch_exits {
                assert!(matches!(out.status.code(), Some(1..=125)), "{context}");
                assert!(out.stdout.is_empty(), "{context}");
            } else {
                assert_eq!(out.status.code(), Some(0), "{context}");
                let status = std::str::from_utf8(&out.stdout)
                    .unwrap()
                    .strip_prefix("continued:")
                    .and_then(|rest| rest.strip_suffix('\n'))
                    .and_then(|rest| rest.parse::<u8>().ok());
                assert!(status.is_some_and(|code| code != 0), "{context}");
                if label == "command not found" {
                    assert_eq!(status, Some(127), "{context}");
                }
            }
            if shell_diagnostic {
                assert!(out.stderr.starts_with(b"zledsh:"), "{context}");
            }
        }
    }
}

#[test]
fn lookup_distinguishes_functions_intrinsics_and_first_path_hit() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    for directory in ["first", "second"] {
        fs::create_dir(home.path().join(directory)).unwrap();
    }
    for name in ["cd", "export", "ordinary"] {
        symlink("/bin/echo", home.path().join("first").join(name)).unwrap();
    }
    symlink("/usr/bin/printf", home.path().join("first/render")).unwrap();
    for name in ["render", "ordinary"] {
        symlink("/usr/bin/false", home.path().join("second").join(name)).unwrap();
    }
    check(
        home.path(),
        r#"PATH=./first:./second
render() { command render 'function\n'; }
ordinary() { command printf 'ordinary function\n'; }
render
command render 'from-path\n'
ordinary
command ordinary first-hit
cd .
export value=kept
command printf '%s\n' "$value"
PATH=./second:./first
command ordinary unexpected
./first/render 'ordinary-status:%s\n' "$?"
command render unexpected
./first/render 'render-status:%s\n' "$?"
unset -f render
render unexpected
./first/render 'unwrapped-status:%s\n' "$?"
PATH=./missing
command -p printf 'standard-path\n'
command render unexpected 2>not-found
./first/render 'missing-status:%s\n' "$?"
"#,
        concat!(
            "function\nfrom-path\nordinary function\nfirst-hit\nkept\n",
            "ordinary-status:1\nrender-status:1\nunwrapped-status:1\n",
            "standard-path\nmissing-status:127\n",
        ),
    );
    assert_eq!(
        fs::read(home.path().join("not-found")).unwrap(),
        b"zledsh: render: command not found\n"
    );
}

#[test]
fn command_function_takes_precedence_over_the_intrinsic_wrapper() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
command() { printf 'function:<%s>:<%s>\n' "$1" "$2"; }
command -v command
command export sample=~
command -v printf | /bin/cat
unset -f command
printf() { /usr/bin/printf 'shadowed\n'; }
command command printf 'utility\n'
"#,
        "function:<-v>:<command>\nfunction:<export>:<sample=~>\nfunction:<-v>:<printf>\nutility\n",
    );
}

#[test]
fn intrinsic_inventory_dispatches_before_path_and_after_functions() {
    use std::{
        fmt::Write,
        os::unix::fs::{PermissionsExt, symlink},
    };

    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    fs::write(root.join("external"), "exit 88\n").unwrap();
    fs::set_permissions(root.join("external"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("input"), "value\n").unwrap();
    fs::write(root.join("sourced"), ":\n").unwrap();
    let required = [
        ("alias", "", 0),
        ("bg", "%1", 1),
        ("cd", ".", 0),
        ("command", "-v :", 0),
        ("fg", "%1", 1),
        ("getopts", "a option -a", 0),
        ("hash", "-r", 0),
        ("jobs", "", 0),
        ("kill", "-s 0 \"$$\"", 0),
        ("read", "value < ./input", 0),
        ("type", ":", 0),
        ("ulimit", "-f", 0),
        ("umask", "", 0),
        ("unalias", "-a", 0),
        ("wait", "", 0),
        // UP: the native fc reports an error without interactive history.
        ("fc", "-l", 1),
    ];
    let additional = [
        ("compgen", "-W alpha -- a", 0),
        ("complete", "-F lookup tool", 0),
        ("dirs", "", 0),
        ("false", "", 1),
        ("local", "variable", 2),
        ("popd", "", 1),
        ("print", "native", 0),
        ("pushd", ".", 0),
        ("pwd", "", 0),
        ("source", "./sourced", 0),
        ("true", "", 0),
    ];
    let mut source = String::from("PATH=./tools\n");
    let mut expected = String::new();
    for (name, args, code) in required.into_iter().chain(additional) {
        symlink("../external", tools.join(name)).unwrap();
        writeln!(source, "command -v {name}").unwrap();
        writeln!(source, "./tools/{name}; external=$?").unwrap();
        writeln!(source, "({name} {args}) >/dev/null 2>&1; native=$?").unwrap();
        writeln!(source, "{name}() {{ return 47; }}").unwrap();
        writeln!(source, "{name} {args}; overridden=$?").unwrap();
        // Once command itself is shadowed, the function must be removed before
        // the intrinsic wrapper can be used again.
        if name == "command" {
            writeln!(source, "unset -f {name}").unwrap();
        }
        writeln!(
            source,
            "(command {name} {args}) >/dev/null 2>&1; wrapped=$?"
        )
        .unwrap();
        writeln!(source, "unset -f {name}").unwrap();
        writeln!(
            source,
            "/usr/bin/printf '%s:%s:%s:%s\\n' \"$external\" \"$native\" \"$overridden\" \"$wrapped\""
        )
        .unwrap();
        writeln!(expected, "{name}\n88:{code}:47:{code}").unwrap();
    }
    check(root, &source, &expected);
}

// Issue 8 cd DESCRIPTION step 9: shorten an overlong absolute curpath
// when the old PWD is its prefix, but retain the absolute value in PWD.
#[test]
fn cd_uses_a_short_relative_operand_at_the_path_max_boundary() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let max = libc::PATH_MAX as usize;
    let mut parent = home.path().canonicalize().unwrap();
    while parent.as_os_str().as_bytes().len() + 201 < max - 16 {
        parent.push("d".repeat(200));
        fs::create_dir(&parent).unwrap();
    }
    let padding = max - 16 - parent.as_os_str().as_bytes().len() - 1;
    if padding > 0 {
        parent.push("d".repeat(padding));
        fs::create_dir(&parent).unwrap();
    }
    let child = "leaf".repeat(8);
    let expected = parent.join(&child);
    assert!(parent.as_os_str().as_bytes().len() < max);
    assert!(expected.as_os_str().as_bytes().len() >= max);
    assert!(
        Command::new("/bin/mkdir")
            .current_dir(&parent)
            .arg(&child)
            .status()
            .unwrap()
            .success()
    );
    let out = shell(home.path())
        .current_dir(&parent)
        .env("PWD", &parent)
        .args([
            "-c",
            "cd -L \"$1\" && printf '%s' \"$PWD\" && : > marker",
            "fixture",
            &child,
        ])
        .output()
        .unwrap();
    let marker = Command::new("/bin/ls")
        .current_dir(&parent)
        .arg(format!("{child}/marker"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, expected.as_os_str().as_bytes());
    assert!(out.stderr.is_empty(), "{out:?}");
    assert!(marker.status.success(), "{marker:?}");
}

// getopts DESCRIPTION requires a new shell to initialize OPTIND to one.
#[test]
fn getopts_ignores_an_inherited_scan_position_at_shell_startup() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("OPTIND", "17")
        .args([
            "-c",
            r#"printf 'initial:%s\n' "$OPTIND"
getopts x: opt -x value tail || exit 42
printf '%s:%s:%s\n' "$opt" "$OPTARG" "$OPTIND""#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"initial:1\nx:value:3\n");
}

// ulimit OPTIONS: a changed soft limit must reach an external child in
// kernel units, without changing the hard limit or the test process.
#[test]
fn ulimit_setters_reach_children_in_kernel_units() {
    let home = tempfile::tempdir().unwrap();
    let witness = std::env::current_exe().unwrap();
    // Darwin counts the process's existing VM mappings when lowering these
    // limits. Use a finite value above that footprint, in KiB.
    let memory_limit_kib: u64 = if cfg!(target_os = "macos") {
        1 << 30
    } else {
        1 << 20
    };
    for (resource, units, kernel_value) in [
        ('c', 2, 1024),
        ('n', 128, 128),
        ('s', 4096, 4 * 1024 * 1024),
        ('d', memory_limit_kib, memory_limit_kib * 1024),
        ('v', memory_limit_kib, memory_limit_kib * 1024),
    ] {
        let script = format!(
            "set -e; ulimit -H -{resource}; ulimit -S -{resource} {units}; ulimit -H -{resource}; ulimit -S -{resource}; \"$1\" --exact invocation_probe --nocapture"
        );
        let out = shell(home.path())
            .env("ZLEDSH_BOUNDARY_PROBE", format!("limit-{resource}"))
            .args(["-c", &script, "limit-fixture"])
            .arg(&witness)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{resource}: {out:?}");
        assert!(out.stderr.is_empty(), "{resource}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        let mut lines = stdout.lines();
        assert_eq!(lines.next(), lines.next(), "{resource}: {stdout}");
        assert_eq!(
            lines.next(),
            Some(units.to_string().as_str()),
            "{resource}: {stdout}"
        );
        assert!(
            lines.any(|line| line == format!("kernel-soft:{kernel_value}")),
            "{resource}: {stdout}"
        );
    }
}

#[test]
fn xsi_type_handles_native_misses_and_later_operands() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("LC_ALL", "C")
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(
            b"type -- ./missing-\xff : /bin/cat",
        ))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        output.stdout,
        b": is a special builtin\n/bin/cat is /bin/cat\n"
    );
    assert!(output.stderr.ends_with(b": not found\n"), "{output:?}");
}

#[test]
fn xsi_type_reports_native_executable_path_without_running_it() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    let name = std::ffi::OsStr::from_bytes(b"native-\xff");
    let path = home.path().join(name);
    match std::fs::write(&path, b"touch executed\n") {
        Ok(()) => {}
        Err(error) if error.raw_os_error() == Some(libc::EILSEQ) => {
            eprintln!("unverified: filesystem rejected the non-UTF-8 type fixture: {error}");
            return;
        }
        Err(error) => panic!("type fixture: {error}"),
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = shell(home.path())
        .env("LC_ALL", "C")
        .env("PATH", home.path())
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(b"type native-\xff"))
        .output()
        .unwrap();
    let expected = [
        b"native-\xff is ".as_slice(),
        path.as_os_str().as_bytes(),
        b"\n",
    ]
    .concat();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(!home.path().join("executed").exists());
}
