"""Sample XSI terminal utility behavior without changing the caller's terminal."""

import os
import pty
import subprocess
import termios

master, slave = pty.openpty()
try:
    env = dict(os.environ, PATH="/usr/bin:/bin", TERM="xterm", LC_ALL="C")
    before = termios.tcgetattr(slave)
    for flag, enabled in (("-onlcr", False), ("onlcr", True)):
        subprocess.run(["stty", flag], env=env, stdin=slave, check=True, timeout=5)
        assert bool(termios.tcgetattr(slave)[1] & termios.ONLCR) == enabled
    termios.tcsetattr(slave, termios.TCSANOW, before)
    print("stty +/-onlcr: pass", flush=True)
    result = subprocess.run(
        ["tabs", "-a"], env=env, stdin=slave, stdout=slave, stderr=subprocess.PIPE, timeout=5
    )
    if result.returncode == 0:
        os.set_blocking(master, False)
        print(f"tabs -a PTY bytes: {os.read(master, 4096).hex()}")
    else:
        print(f"tabs -a: status={result.returncode}; {result.stderr.decode(errors='replace').strip()}")
finally:
    os.close(slave)
    os.close(master)
