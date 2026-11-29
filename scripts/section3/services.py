"""Container-only witnesses for rows requiring privileged setup."""
from contextlib import contextmanager
import gzip
import os
import pwd
from pathlib import Path
import pty
import re
import select
import socket
import subprocess
import time


NAMES = {'at', 'batch', 'crontab', 'localedef', 'logger', 'logname',
         'lp', 'mailx', 'newgrp', 'tabs', 'who', 'write'}
ACCOUNT = dict(user=1900, group=1900, extra_groups=[1901, 5])


class FixtureBlocked(Exception):
    pass


def wait_for(read, expected, seconds=12):
    limit = time.monotonic() + seconds
    while time.monotonic() < limit:
        if expected in read():
            return
        time.sleep(0.1)
    raise FixtureBlocked(f'fixture sink did not receive {expected!r} in {seconds}s')


@contextmanager
def daemon(*argv):
    with subprocess.Popen(argv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()


@contextmanager
def login(account):
    pid, fd = pty.fork()
    if not pid:
        os.execve('/bin/login', ['login', '-f', account],
                  {'PATH': '/usr/bin:/bin', 'TERM': 'xterm', 'LC_ALL': 'C'})
    try:
        yield fd
    finally:
        os.close(fd)
        os.waitpid(pid, 0)


def terminal_output(fd, pattern, seconds=8):
    received = b''
    limit = time.monotonic() + seconds
    while not re.search(pattern, received):
        timeout = limit - time.monotonic()
        if timeout <= 0 or not select.select([fd], [], [], timeout)[0]:
            raise FixtureBlocked(f'login PTY did not produce {pattern!r}: {received!r}')
        received += os.read(fd, 4096)
    return received


def probe(name, binary, path):
    os.chown(path, 1900, 1900)
    env = dict(PATH='/nonexistent', LC_ALL='C', HOME=str(path), TERM='xterm', TZ='UTC0')
    def run(argv, data=b'', **kwargs):
        return subprocess.run(argv, input=data, capture_output=True, timeout=12,
                              cwd=path, env=env, **ACCOUNT, **kwargs)

    def shell(source, *args):
        return [binary, '-c', source, 'section3', *args]

    lookup = run(shell('command -p -v "$1"', name))
    resolution = lookup.stdout.decode().strip()
    assert lookup.returncode == 0 and resolution.startswith('/') and os.access(resolution, os.X_OK), lookup
    routes = [[resolution], shell('command -p "$@"', name)]
    if name in ('at', 'batch'):
        with daemon('/usr/sbin/atd', '-f'):
            for route in routes:
                when = ['-t', '203701010000'] if name == 'at' else []
                out = run([*route, *when], b'/bin/true\n')
                assert out.returncode == 0, out
                match = re.search(rb'job (\d+)', out.stderr + out.stdout)
                assert match, out
                job = match[1].decode()
                listed = run(['/usr/bin/at', '-l'])
                assert re.search(rb'^' + match[1] + rb'\s', listed.stdout, re.M), listed
                removed = run(['/usr/bin/at', '-r', job])
                assert removed.returncode == 0, removed
                assert not re.search(rb'^' + match[1] + rb'\s', run(['/usr/bin/at', '-l']).stdout, re.M)
    elif name == 'crontab':
        for route in routes:
            schedule = f'SHELL=/bin/dash\n* * * * * /bin/echo cron-fired >> {path}/fired\n'.encode()
            out = run(route, schedule)
            assert out.returncode == 0 and not out.stderr, out
            assert run(['/usr/bin/crontab', '-l']).stdout == schedule
        try:
            with daemon('/usr/sbin/cron', '-f'):
                wait_for(lambda: (path / 'fired').read_bytes() if (path / 'fired').exists() else b'',
                         b'cron-fired\n', 70)
        finally:
            run(['/usr/bin/crontab', '-r'])
    elif name == 'localedef':
        charmap = path / 'UTF-8'
        with gzip.open('/usr/share/i18n/charmaps/UTF-8.gz', 'rb') as source:
            charmap.write_bytes(source.read())
        for i, route in enumerate(routes):
            directory = path / str(i)
            directory.mkdir()
            os.chown(directory, 1900, 1900)
            out = run([*route, '-i', 'en_US', '-f', str(charmap), str(directory / 'en_US.UTF-8')])
            assert out.returncode == 0 and not out.stderr, out
            locale = subprocess.run(['/usr/bin/locale', 'charmap'], env={**env, 'LC_ALL': 'en_US.UTF-8',
                                    'LOCPATH': str(directory)}, capture_output=True, **ACCOUNT)
            assert locale.returncode == 0 and locale.stdout == b'UTF-8\n' and not locale.stderr, locale
    elif name == 'logger':
        with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as receiver:
            receiver.bind('/dev/log')
            try:
                os.chmod('/dev/log', 0o666)
                receiver.settimeout(4)
                for route in routes:
                    out = run([*route, '-t', 'section3', 'frozen-message'])
                    assert out.returncode == 0 and not out.stdout and not out.stderr, out
                    assert b'section3: frozen-message' in receiver.recv(4096)
            finally:
                Path('/dev/log').unlink(missing_ok=True)
    elif name == 'mailx':
        spool = Path('/var/mail/recipient')
        for i, route in enumerate(routes):
            marker = f'section3-mail-{i}'.encode()
            out = run([*route, '-s', 'Section 3 fixture', 'recipient'], marker + b'\n')
            assert out.returncode == 0, out
            wait_for(lambda: spool.read_bytes() if spool.exists() else b'', marker + b'\n')
    elif name == 'newgrp':
        for route in routes:
            out = run([*route, 'fixture-alt'], b'/usr/bin/id -g\nexit\n')
            assert out.returncode == 0 and out.stdout == b'1901\n' and not out.stderr, out
    elif name == 'tabs':
        import pyte
        for route in routes:
            # The emulator starts with 8-column stops. After tabs -4, B must
            # land at column 5 (index 4) when following A and a horizontal tab.
            out = run([*route, '-T', 'xterm', '-4'])
            assert out.returncode == 0 and not out.stderr, out
            screen = pyte.Screen(80, 24)
            stream = pyte.Stream(screen)
            stream.feed(out.stdout.decode('ascii') + '\rA\tB')
            assert screen.display[0].startswith('A   B'), (out, screen.display[0])
    elif name in ('logname', 'who', 'write'):
        # login(1), not a synthesized utmp entry, owns registration.
        Path('/run/utmp').touch(exist_ok=True)
        with login('recipient') as receiver:
            os.write(receiver, b'PS1=; /usr/bin/stty -echo; /usr/bin/mesg y; '
                               b'/usr/bin/printf "RECV_%s\\n" "$(/usr/bin/tty)"\n')
            ready = terminal_output(receiver, rb'RECV_/dev/pts/\d+\r\n')
            terminal = re.search(rb'RECV_/dev/(pts/\d+)\r\n', ready)[1]
            for i, route in enumerate(routes):
                if name == 'write':
                    with login('fixture') as sender:
                        command = resolution if i == 0 else f"{binary} -c 'command -p write recipient'"
                        if i == 0:
                            command += ' recipient'
                        os.write(sender, f'/usr/bin/mesg y; /usr/bin/printf "payload-%d\\n" {i} | '
                                         f'{command}; /usr/bin/printf "WRITE_%s\\n" "$?"\n'.encode())
                        sent = terminal_output(sender, rb'WRITE_[0-9]+\r\n')
                        assert b'WRITE_0\r\n' in sent, sent
                        terminal_output(receiver, f'payload-{i}\r+\n'.encode())
                elif name == 'who':
                    out = run(route)
                    assert out.returncode == 0 and not out.stderr, out
                    assert re.search(rb'^recipient\s+' + terminal + rb'\s', out.stdout, re.M), out
                else:
                    command = resolution if i == 0 else f"{binary} -c 'command -p logname'"
                    os.write(receiver, f'{command}; /usr/bin/printf "LOG_%s\\n" "$?"\n'.encode())
                    received = terminal_output(receiver, rb'LOG_[0-9]+\r\n')
                    assert received == b'recipient\r\nLOG_0\r\n', received
    elif name == 'lp':
        path.chmod(0o711)
        sink = path / 'sink'
        sink.mkdir()
        account = pwd.getpwnam('lp')
        os.chown(sink, account.pw_uid, account.pw_gid)
        output = sink / 'print-sink'
        backend = Path('/usr/lib/cups/backend/section3sink')
        # A local CUPS backend is just the test sink, not a replacement lp.
        # DEVICE_URI is set by the private queue below, not by the submitter.
        with backend.open('x') as script:
            script.write("#!/bin/dash\nset -eu\n"
                         "case $# in 0) exit 0;; 5) exec /bin/cat >\"${DEVICE_URI#section3sink:}\";; "
                         "6) exec /bin/cat -- \"$6\" >\"${DEVICE_URI#section3sink:}\";; *) exit 1;; esac\n")
        backend.chmod(0o755)
        try:
            with daemon('/usr/sbin/cupsd', '-f') as cups:
                wait_for(lambda: b'ready' if Path('/run/cups/cups.sock').is_socket() else b'', b'ready')
                if cups.poll() is not None:
                    raise FixtureBlocked('isolated cupsd exited')
                queue = subprocess.run(['/usr/sbin/lpadmin', '-p', 'frozen', '-E', '-o', 'job-sheets-default=none,none',
                                        '-v', f'section3sink:{output}', '-m', 'raw'],
                                       capture_output=True, timeout=12)
                if queue.returncode != 0:
                    raise FixtureBlocked(f'CUPS could not set up the file sink: {queue.stderr!r}')
                try:
                    for i, route in enumerate(routes):
                        output.unlink(missing_ok=True)
                        payload = f'section3-print-{i}\n'.encode()
                        out = run([*route, '-d', 'frozen', '-o', 'raw'], payload)
                        assert out.returncode == 0 and b'frozen-' in out.stdout, out
                        try:
                            wait_for(lambda: output.read_bytes() if output.exists() else b'', payload)
                        except FixtureBlocked as error:
                            details = Path('/var/log/cups/error_log').read_bytes()[-1800:]
                            jobs = subprocess.run(['/usr/bin/lpstat', '-W', 'all', '-l', '-o'], capture_output=True, timeout=4)
                            raise FixtureBlocked(f'{error}; CUPS: {details!r}; jobs: {jobs.stdout!r}') from error
                        assert output.read_bytes() == payload
                finally:
                    subprocess.run(['/usr/sbin/lpadmin', '-x', 'frozen'], capture_output=True, timeout=12)
        finally:
            backend.unlink()
    return dict(name=name, resolution=resolution, lookup_status=0,
                status='verified-fixture', route='direct and command -p')
