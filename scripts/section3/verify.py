#!/usr/bin/env python3
"""Run the frozen Section 3 checks, writing one JSON result per requirement."""
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import socket
import stat
import struct
import subprocess
import sys
import tempfile


# args, stdin, expected stdout, expected exit status. None means that the
# case below checks a structured value rather than literal stdout.
CASES = {
    '[': (['x', '=', 'x', ']'], '', '', 0),
    'awk': (['{ print $2 }'], 'a b\n', 'b\n', 0),
    'basename': (['/tmp/a.c', '.c'], '', 'a\n', 0),
    'bc': ([], 'scale=2; 1/8\n', None, 0),
    'cat': (['a', 'b'], '', 'one\ntwo\n', 0),
    'cksum': (['a'], '', '815791956 4 a\n', 0),
    'cmp': (['a', 'b'], '', None, 1),
    'comm': (['-12', 'a', 'a'], '', 'one\n', 0),
    'cp': (['a', 'out'], '', '', 0),
    'csplit': (['lines', '2'], '', '2\n2\n', 0),
    'cut': (['-d', ':', '-f', '2'], 'a:b:c\n', 'b\n', 0),
    'date': (['-u', '+%Y-%m-%d'], '', None, 0),
    'dd': (['if=lines', 'of=out', 'bs=2', 'count=1'], '', '', 0),
    'df': (['-P', '.'], '', None, 0),
    'diff': (['-u', 'a', 'b'], '', None, 1),
    'dirname': (['/tmp/file'], '', '/tmp\n', 0),
    'du': (['-sk', 'a'], '', None, 0),
    'echo': (['one', 'two'], '', 'one two\n', 0),
    'ed': (['-s'], 'a\nhello\n.\nw out\nq\n', '', 0),
    'env': (['-i', 'FROZEN=yes', '/usr/bin/printenv', 'FROZEN'], '', 'yes\n', 0),
    'expand': (['-t', '4'], 'x\ty\n', 'x   y\n', 0),
    'expr': (['2', '+', '3'], '', '5\n', 0),
    'file': (['directory'], '', None, 0),
    'find': (['directory', '-name', 'needle', '-print'], '', 'directory/needle\n', 0),
    'fold': (['-w', '3'], 'abcdef\n', 'abc\ndef\n', 0),
    'gencat': (['out', 'catalog.msg'], '', '', 0),
    'getconf': (['PATH_MAX', '.'], '', None, 0),
    'gettext': (['unknown-message'], '', 'unknown-message', 0),
    'grep': (['two'], 'one\ntwo\n', 'two\n', 0),
    'head': (['-n', '1'], 'one\ntwo\n', 'one\n', 0),
    'iconv': (['-f', 'UTF-8', '-t', 'ISO-8859-1'], 'é\n', b'\xe9\n', 0),
    'id': (['-u'], '', f'{os.geteuid()}\n', 0),
    'join': (['join1', 'join2'], '', 'k one two\n', 0),
    'ln': (['a', 'out'], '', '', 0),
    'locale': (['charmap'], '', None, 0),
    'ls': (['-1', 'directory'], '', 'needle\n', 0),
    'm4': ([], "define(`k',`hello')dnl\nk\n", 'hello\n', 0),
    'mkdir': (['-p', 'out/sub'], '', '', 0),
    'mkfifo': (['out'], '', '', 0),
    'msgfmt': (['-o', 'out', 'messages.po'], '', '', 0),
    'mv': (['a', 'out'], '', '', 0),
    'ngettext': (['one', 'many', '2'], '', 'many', 0),
    'nice': (['-n', '5', '/bin/echo', 'child'], '', 'child\n', 0),
    'nohup': (['/bin/dash', '-c', 'kill -HUP $$; echo survived'], '', 'survived\n', 0),
    'od': (['-A', 'n', '-t', 'x1'], b'\xff\x12', None, 0),
    'paste': (['a', 'b'], '', 'one\ttwo\n', 0),
    'patch': (['a'], '--- a\n+++ a\n@@ -1 +1 @@\n-one\n+changed\n', None, 0),
    'pathchk': (['-p', 'a/b'], '', '', 0),
    'pr': (['-t'], 'one\ntwo\n', 'one\ntwo\n', 0),
    'printf': (['%2$s:%1$s:%2$s\\n', 'one', 'two'], '', 'two:one:two\n', 0),
    'ps': (['-p', str(os.getpid()), '-o', 'pid='], '', None, 0),
    'readlink': (['link'], '', 'a\n', 0),
    'realpath': (['link'], '', None, 0),
    'rm': (['a'], '', '', 0),
    'rmdir': (['empty'], '', '', 0),
    'sed': (['s/one/two/'], 'one\n', 'two\n', 0),
    'sh': (['-c', '/usr/bin/printf "%s\\n" "$1"', 'fixture', 'candidate'], '', 'candidate\n', 0),
    'sleep': (['0'], '', '', 0),
    'sort': ([], 'b\na\n', 'a\nb\n', 0),
    'split': (['-l', '1', 'lines', 'out'], '', '', 0),
    'strings': (['-a', 'binary'], '', 'payload\n', 0),
    'tail': (['-n', '1'], 'one\ntwo\n', 'two\n', 0),
    'tee': (['out'], 'one\n', 'one\n', 0),
    'test': (['x', '=', 'x'], '', '', 0),
    'time': (['-p', '/bin/dash', '-c', 'exit 7'], '', '', 7),
    'timeout': (['1', '/bin/sleep', '3'], '', '', 124),
    'touch': (['-t', '202401010000', 'out'], '', '', 0),
    'tput': (['cols'], '', None, 0),
    'tr': (['a-z', 'A-Z'], 'one\n', 'ONE\n', 0),
    'tsort': ([], 'a b\nb c\n', 'a\nb\nc\n', 0),
    'uname': (['-s'], '', 'Linux\n', 0),
    'unexpand': (['-t', '4'], '    x\n', '\tx\n', 0),
    'uniq': ([], 'one\none\ntwo\n', 'one\ntwo\n', 0),
    'uudecode': (['-o', 'out'], 'begin-base64 644 payload\nb25lCg==\n====\n', '', 0),
    'uuencode': (['-m', 'payload'], 'one\n', None, 0),
    'wc': (['-c', 'large'], '', None, 0),
    'xargs': (['-n', '2', '/bin/echo'], 'one two\n', 'one two\n', 0),
}

# Native utility cases execute in the candidate shell; no host-shell result
# can establish the current-shell semantics of these names.
SHELL = {
    'pwd': ('pwd -P', None),
    'true': ('true', ''),
    'false': ('false', ''),
    'alias': ('alias frozen="/usr/bin/printf yes"\nfrozen', 'yes'),
    'cd': ('cd directory && case $PWD in */directory) /usr/bin/printf yes;; esac', 'yes'),
    'command': ('command -p printf %s yes && case $PATH in /nonexistent) /usr/bin/printf ok;; esac', 'yesok'),
    'getopts': ('set -- -a value; getopts a: opt && /usr/bin/printf "%s:%s" "$opt" "$OPTARG"', 'a:value'),
    'hash': ('PATH=/usr/bin:/bin; hash wc && hash', '/usr/bin/wc\n'),
    'kill': ('/bin/sleep 5 & p=$!; kill -s TERM "$p" && { wait "$p"; /usr/bin/test "$?" -gt 128; } && /usr/bin/printf yes', 'yes'),
    'read': ('/usr/bin/printf "one two\\n" >fields; read x y <fields && /usr/bin/printf "%s:%s" "$x" "$y"', 'one:two'),
    'ulimit': ('ulimit -S -f', 'unlimited\n'),
    'umask': ('umask 027 && umask', '0027\n'),
    'unalias': ('alias frozen=missing; unalias frozen && alias', ''),
    'wait': ('(exit 7) & wait "$!"; /usr/bin/printf %s "$?"', '7'),
}

BLOCKERS = {
    'at': 'no at provider or isolated scheduling daemon in the image',
    'batch': 'no batch provider or isolated scheduling daemon in the image',
    'crontab': 'no crontab provider or isolated cron daemon in the image',
    'localedef': 'image has no locale source/charmap data or writable system locale target for this non-root run',
    'logger': 'no local syslog socket or receiving service in the image',
    'logname': 'no login record for this container process',
    'lp': 'no lp provider or isolated print service in the image',
    'mailx': 'no mailx provider or isolated local delivery service in the image',
    'newgrp': 'fixture account has no second authorized group and no independent group-login harness',
    'tabs': 'no terminal emulator that can observe actual tab stops; a PTY byte stream is insufficient',
    'who': 'no login database with a known session in this container',
    'write': 'no write provider or second authenticated terminal session in the image',
}


def setup(path):
    for name, data in (
        ('a', b'one\n'), ('b', b'two\n'), ('lines', b'a\nb\n'),
        ('binary', b'\x00payload\x00'), ('join1', b'k one\n'), ('join2', b'k two\n'),
        ('catalog.msg', b'$set 1\n1 hello\n'),
        ('messages.po', b'msgid "one"\nmsgstr "translated"\n'),
    ):
        (path / name).write_bytes(data)
    (path / 'empty').mkdir()
    (path / 'directory').mkdir()
    (path / 'directory/needle').touch()
    (path / 'link').symlink_to('a')


def probe(name, binary, path):
    env = dict(PATH='/nonexistent', LC_ALL='C', HOME=str(path), TERM='xterm', TZ='UTC0')

    def run(argv, data=b'', terminal=False):
        if isinstance(data, str):
            data = data.encode()
        if not terminal:
            return subprocess.run(argv, input=data, capture_output=True, cwd=path, env=env, timeout=12)
        master, slave = pty.openpty()
        try:
            return subprocess.run(argv, stdin=slave, capture_output=True, cwd=path, env=env, timeout=12)
        finally:
            os.close(slave)
            os.close(master)

    def shell(source, *args):
        return [binary, '-c', source, 'section3', *args]

    lookup = run(shell('command -p -v "$1"', name))
    resolution = lookup.stdout.decode(errors='replace').strip()
    result = {'name': name, 'resolution': resolution, 'lookup_status': lookup.returncode}
    if name in BLOCKERS:
        result.update(status='blocked', reason=BLOCKERS[name])
        return result
    assert lookup.returncode == 0 and resolution and not lookup.stderr, result
    if name in SHELL:
        command, expected = SHELL[name]
        out = run(shell(command))
        if name == 'pwd':
            expected = str(path) + '\n'
        assert out.returncode == (1 if name == 'false' else 0) and out.stdout == expected.encode(), out
        # A killed background process may generate a shell job diagnostic.
        assert name == 'kill' or not out.stderr, out
        result.update(status='verified-fixture', route='native shell')
        return result
    assert resolution.startswith('/') and os.access(resolution, os.X_OK), result
    if name == 'sh':
        assert os.path.samefile(binary, resolution), result
    if name == 'wc':
        with (path / 'large').open('wb') as file:
            file.truncate(4294967297)
    if name == 'mesg':
        for route in ([resolution], shell('command -p "$@"', name)):
            master, slave = pty.openpty()
            try:
                for args, code in ((['n'], 1), ([], 1), (['y'], 0), ([], 0)):
                    out = subprocess.run([*route, *args], stdin=slave, stderr=slave,
                                         stdout=subprocess.PIPE, cwd=path, env=env, timeout=12)
                    assert out.returncode == code and bool(out.stdout) == (not args), out
                    assert bool(os.fstat(slave).st_mode & stat.S_IWGRP) == (code == 0), out
                os.set_blocking(master, False)
                try:
                    diagnostics = os.read(master, 4096)
                except BlockingIOError:
                    diagnostics = b''
                assert not diagnostics, diagnostics
            finally:
                os.close(slave)
                os.close(master)
        result.update(status='verified-fixture', route='direct and command -p on a PTY')
        return result
    if name == 'renice':
        # Use a fresh child for each route; raising its nice value is irreversible
        # to the unprivileged fixture account and never changes the runner.
        direct = [resolution]
        delegated = shell('command -p "$@"', name)
        for route in (direct, delegated):
            with subprocess.Popen(['/bin/sleep', '30']) as child:
                try:
                    before = os.getpriority(os.PRIO_PROCESS, child.pid)
                    assert before < 19, 'fixture child already has the highest nice value'
                    out = run([*route, '-n', str(before + 1), '-p', str(child.pid)])
                    assert out.returncode == 0 and not out.stderr, out
                    assert os.getpriority(os.PRIO_PROCESS, child.pid) == before + 1, out
                finally:
                    child.terminate()
        result.update(status='verified-fixture', route='direct and command -p')
        return result
    extras = {
        'ar': (['-t', 'archive'], '', 'a\n', 0),
        'chgrp': ([str(os.getegid()), 'a'], '', '', 0),
        'chmod': (['640', 'a'], '', '', 0),
        'chown': ([str(os.geteuid()), 'a'], '', '', 0),
        'pax': (['-f', 'archive'], '', 'a\n', 0),
        'stty': (['-a'], '', None, 0),
        'tty': ([], '', None, 0),
    }
    args, data, expected, code = CASES.get(name, extras.get(name, (None,) * 4))
    assert args is not None, f'no fixture for {name}'
    dispatch = lambda a: shell('command -p "$@"', name, *a)
    for delegated in (False, True):
        route = dispatch if delegated else lambda a: [resolution, *a]
        if name in ('ar', 'pax'):
            (path / 'archive').unlink(missing_ok=True)
            create = ['-rc', 'archive', 'a'] if name == 'ar' else ['-w', '-x', 'ustar', '-f', 'archive', 'a']
            created = run(route(create))
            assert created.returncode == 0 and not created.stdout and not created.stderr, created
        output = run(route(args), data, terminal=name in ('stty', 'tty'))
        stdout, stderr = output.stdout, output.stderr
        assert output.returncode == code, output
        if expected is not None:
            assert stdout == (expected.encode() if isinstance(expected, str) else expected), output
        if name == 'cmp':
            assert re.search(rb'a.*b.*(?:byte|char).*1', stdout), output
        if name == 'time':
            assert re.fullmatch(rb'(?:\n)?real [0-9.]+\nuser [0-9.]+\nsys [0-9.]+\n', stderr), output
        elif name == 'dd':
            assert b'1+0 records in' in stderr and b'1+0 records out' in stderr, output
        else:
            assert not stderr, output
        patterns = {
            'bc': rb'0?\.12\n', 'date': rb'[0-9]{4}-[0-9]{2}-[0-9]{2}\n',
            'df': rb'(?s)Filesystem.*1024-blocks[^\n]*\n.+',
            'du': rb'[0-9]+\s+a\n', 'file': rb'directory:\s+directory\n',
            'getconf': rb'[1-9][0-9]*\n', 'locale': rb'(?:ANSI_X3\.4-1968|US-ASCII|ASCII)\n',
            'tput': rb'[1-9][0-9]*\n', 'tty': rb'/dev/pts/[0-9]+\n',
            'stty': rb'(?s).*speed [0-9]+ baud.*',
            'uuencode': rb'begin-base64 [0-7]+ payload\nb25lCg==\n====\n',
        }
        if name in patterns:
            assert re.fullmatch(patterns[name], stdout), output
        if name == 'diff':
            assert b'-one\n+two\n' in stdout, output
        if name in ('od', 'wc', 'ps'):
            assert stdout.split() == {'od': [b'ff', b'12'], 'wc': [b'4294967297', b'large'],
                                      'ps': [str(os.getpid()).encode()]}[name], output
        if name in ('pwd', 'realpath'):
            assert stdout == (str(path if name == 'pwd' else path / 'a') + '\n').encode(), output
        outputs = {'cp': b'one\n', 'mv': b'one\n', 'dd': b'a\n', 'ed': b'hello\n',
                   'tee': b'one\n', 'uudecode': b'one\n'}
        if name in outputs:
            assert (path / 'out').read_bytes() == outputs[name], name
            (path / 'out').unlink()
        if name in ('split', 'csplit'):
            files = ['outaa', 'outab'] if name == 'split' else ['xx00', 'xx01']
            for file, contents in zip(files, (b'a\n', b'b\n')):
                assert (path / file).read_bytes() == contents, file
                (path / file).unlink()
        if name in ('chown', 'chgrp', 'chmod'):
            info = (path / 'a').stat()
            assert info.st_uid == os.geteuid() and info.st_gid == os.getegid()
            if name == 'chmod':
                assert stat.S_IMODE(info.st_mode) == 0o640
                (path / 'a').chmod(0o600)
        if name == 'ln':
            assert (path / 'out').samefile(path / 'a')
            (path / 'out').unlink()
        if name == 'mkdir':
            assert (path / 'out/sub').is_dir()
            (path / 'out/sub').rmdir()
        if name == 'mkfifo':
            assert stat.S_ISFIFO((path / 'out').stat().st_mode)
            (path / 'out').unlink()
        if name in ('gencat', 'msgfmt', 'touch'):
            assert (path / 'out').is_file()
            if name == 'touch':
                assert (path / 'out').stat().st_mtime == 1704067200
            else:
                assert (path / 'out').stat().st_size > 0
            (path / 'out').unlink()
        if name in ('mv', 'rm'):
            assert not (path / 'a').exists()
            (path / 'a').write_bytes(b'one\n')
        if name == 'rmdir':
            assert not (path / 'empty').exists()
            (path / 'empty').mkdir()
        if name == 'patch':
            assert (path / 'a').read_bytes() == b'changed\n'
            (path / 'a').write_bytes(b'one\n')
        if name == 'printf':
            invalid = run(route(['%d', 'not-a-number']))
            assert invalid.returncode > 0 and invalid.stderr, invalid
        if delegated:
            assert stdout == direct_stdout or name in ('df', 'date', 'tty', 'stty'), output
            # Ignore only the diagnostic prefix derived from direct argv[0].
            assert name in ('time', 'dd') or stderr == direct_stderr.replace(os.fsencode(resolution) + b':', name.encode() + b':'), output
        direct_stdout, direct_stderr = stdout, stderr
    result.update(status='verified-fixture', route='direct and command -p')
    return result


def entry(name, binary, supervise=False):
    import services

    with tempfile.TemporaryDirectory() as scratch:
        path = Path(scratch)
        setup(path)
        try:
            if supervise and name in services.NAMES:
                return services.probe(name, binary, path)
            return probe(name, binary, path)
        except services.FixtureBlocked as error:
            return dict(name=name, status='blocked', reason=str(error))
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            return dict(name=name, status='failed', reason=str(error))


def main():
    import services

    if not __debug__:
        raise SystemExit('the Section 3 fixtures require assertions enabled')
    binary = sys.argv[1]
    assert os.path.isabs(binary) and os.access(binary, os.X_OK)
    names = [line.split('|', 1)[0] for line in Path(__file__).with_name('requirements.txt').read_text().splitlines()]
    assert len(names) == len(set(names)) == 112
    assert set(names) == set(CASES) | set(SHELL) | set(BLOCKERS) | {
        'ar', 'chgrp', 'chmod', 'chown', 'mesg', 'pax', 'renice', 'stty', 'tty',
    }, set(names) - set(CASES) - set(SHELL) - set(BLOCKERS)
    assert set(BLOCKERS) == services.NAMES
    if len(sys.argv) == 4 and sys.argv[2] == '--entry':
        assert os.geteuid() != 0 and sys.argv[3] in names
        print(json.dumps(entry(sys.argv[3], binary)))
        return 0
    options = sys.argv[2:]
    assert options in ([], ['--services'], ['--services-only']) or (
        len(options) == 2 and options[0] == '--services-only' and options[1] in services.NAMES
    )
    supervise = bool(options)
    if supervise:
        assert os.geteuid() == 0 and Path('/.dockerenv').exists(), 'use the disposable container'
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
            for _, interface in socket.if_nameindex():
                flags = fcntl.ioctl(sock, 0x8913, struct.pack('16sh', interface.encode(), 0))
                assert interface == 'lo' or not struct.unpack_from('H', flags, 16)[0] & 1, (
                    'run with docker --network none'
                )
    else:
        assert os.geteuid() != 0, 'run as the isolated unprivileged fixture account'
    if options and options[0] == '--services-only':
        names = [name for name in names if name in services.NAMES and (len(options) == 1 or name == options[1])]
    success = True
    for name in names:
        if supervise and name not in services.NAMES:
            worker = subprocess.run([sys.executable, __file__, binary, '--entry', name],
                                    capture_output=True, timeout=30, **services.ACCOUNT)
            result = (json.loads(worker.stdout) if worker.returncode == 0 else
                      dict(name=name, status='failed', reason=repr(worker)))
        else:
            result = entry(name, binary, supervise)
        print(json.dumps(result), flush=True)
        success &= result['status'] == 'verified-fixture'
    return 0 if success else 1


if __name__ == '__main__':
    sys.exit(main())
