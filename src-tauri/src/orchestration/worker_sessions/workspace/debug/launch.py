"""Fixed, sealed bootstrap inside the offline PID namespace. No CLI inputs."""
import os
import re
import subprocess


def isolated(argv, *, capture=False):
    return subprocess.run(
        argv,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE if capture else subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env={"PATH": "/usr/bin:/bin", "LANG": "C", "HOME": "/tmp"},
        cwd="/review",
        check=True,
        timeout=8,
        close_fds=True,
    ).stdout


version = isolated(["/usr/bin/gdb", "-nx", "-nh", "--version"], capture=True)
if not re.fullmatch(rb"GNU gdb[^\r\n]{0,150} 15\.[0-9]+(?:\.[0-9]+)*", version.splitlines()[0]):
    raise SystemExit(2)
isolated([
    "/usr/bin/gcc", "-std=c17", "-pedantic-errors", "-O0", "-g", "-Werror",
    "-fno-omit-frame-pointer", "-o", "/tmp/approved-c", "/review/source.c",
])
os.execve(
    "/usr/bin/gdb",
    [
        "/usr/bin/gdb", "-nx", "-nh", "-q", "--interpreter=dap",
        "-iex", "set auto-load off",
        "-iex", "set debuginfod enabled off",
        "-iex", "set startup-with-shell off",
        "-iex", "set disable-randomization off",
        "-iex", "set confirm off",
    ],
    {"PATH": "/usr/bin:/bin", "LANG": "C", "HOME": "/tmp", "DEBUGINFOD_URLS": ""},
)
