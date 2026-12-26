#!/usr/bin/python3 -I
"""Linux user-systemd executor for taomni-remote-exec.v1. No remote command strings."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import sqlite3
import subprocess
import sys
import time
import uuid

CONTRACT = "taomni-remote-exec.v1"
CONFIG = Path("/etc/taomni/remote-exec.json")
STATE = Path.home() / ".local/state/taomni-remote"
MAX_LEASE = 3_600_000
MAX_RUNTIME = 24 * MAX_LEASE


def require(condition):
    if not condition:
        raise ValueError("invalid request or unverified execution state")


def now():
    return time.time_ns() // 1_000_000


def trusted(path):
    require(path.is_absolute() and path.resolve(strict=True) == path)
    for item in (path, *path.parents):
        stat = item.stat()
        require(stat.st_uid == 0 and stat.st_mode & 0o022 == 0)


def settings():
    require(os.getuid() != 0 and Path("/sys/fs/cgroup/cgroup.controllers").is_file())
    trusted(CONFIG)
    data = json.loads(CONFIG.read_text(encoding="utf-8"))
    root = Path(data["root"])
    require(root.is_absolute() and root.is_dir() and root.resolve() == root)
    require(root != Path("/") and not STATE.resolve().is_relative_to(root))
    require(isinstance(data["tasks"], dict) and data["tasks"])
    for argv in data["tasks"].values():
        require(isinstance(argv, list) and argv and all(isinstance(s, str) for s in argv))
        program = Path(argv[0])
        trusted(program)
        require(program.is_file() and os.access(program, os.X_OK))
    return data


def database(path):
    db = sqlite3.connect(path, isolation_level="IMMEDIATE", timeout=3)
    db.row_factory = sqlite3.Row
    db.execute("""CREATE TABLE IF NOT EXISTS jobs(
        id TEXT PRIMARY KEY, cmd TEXT UNIQUE NOT NULL, binding TEXT UNIQUE NOT NULL,
        task TEXT NOT NULL, epoch INTEGER NOT NULL, expires INTEGER NOT NULL,
        deadline INTEGER NOT NULL, launched INTEGER NOT NULL DEFAULT 0,
        spec TEXT NOT NULL, phase TEXT NOT NULL, stop INTEGER NOT NULL DEFAULT 0,
        exit_code INTEGER, cgroup TEXT)""")
    return db


def forced_command(command, executable):
    # OpenSSH passes the original command as text. Only parse the v1 argv, never evaluate it.
    require(command and len(command) < 8192 and "\n" not in command and "\r" not in command)
    words = shlex.split(command)
    require(len(words) >= 2 and words[0] in (executable, "taomni-remote-exec"))
    require(words[1] in {"probe", "start", "renew", "status", "stop"})
    return words[1:]


def parse(argv):
    parser = argparse.ArgumentParser(allow_abbrev=False)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("probe", allow_abbrev=False).add_argument("--contract", required=True)
    for name in ("start", "renew", "status", "stop"):
        arg = sub.add_parser(name, allow_abbrev=False)
        arg.add_argument("--exec-id", required=True)
        if name == "start":
            for field in ("run-id", "task-id", "dispatch-id", "root"):
                arg.add_argument("--" + field, required=True)
            arg.add_argument("--epoch", type=int, required=True)
        else:
            arg.add_argument("--cmd-id", required=name == "renew")
        if name in ("start", "renew"):
            arg.add_argument("--expires-ms", type=int, required=True)
    args = parser.parse_args(argv)
    if args.action == "probe":
        require(args.contract == CONTRACT)
    else:
        require(re.fullmatch(r"sshx-[0-9a-f]{32}", args.exec_id))
    return args


def spec(config, task):
    argv = config["tasks"].get(task)
    require(argv)
    return hashlib.sha256(json.dumps([config["root"], argv]).encode()).hexdigest()


def reserve(db, args, config, clock):
    require(args.root == config["root"] and args.epoch >= 0)
    require(0 < args.expires_ms - clock <= MAX_LEASE)
    ids = [args.run_id, args.task_id, args.dispatch_id]
    require(all(re.fullmatch(r"[\w.:-]{1,200}", item) for item in ids))
    binding = json.dumps(ids + [args.epoch])
    digest = spec(config, args.task_id)
    with db:
        db.execute("BEGIN IMMEDIATE")
        row = db.execute("SELECT * FROM jobs WHERE id=?", (args.exec_id,)).fetchone()
        if row:
            require(row["binding"] == binding and row["spec"] == digest)
            require(row["launched"] and row["expires"] > clock and not row["stop"])
            return row["cmd"], False
        require(not db.execute("""SELECT 1 FROM jobs WHERE task=? AND
            (phase!='reclaimed' OR epoch>=?)""", (args.task_id, args.epoch)).fetchone())
        command = uuid.uuid4().hex
        db.execute("""INSERT INTO jobs(id,cmd,binding,task,epoch,expires,deadline,spec,phase)
            VALUES(?,?,?,?,?,?,?,?,'starting')""",
                   (args.exec_id, command, binding, args.task_id, args.epoch, args.expires_ms,
                    clock + MAX_RUNTIME, digest))
        return command, True


def lookup(db, execution, command=None):
    row = db.execute("SELECT * FROM jobs WHERE id=?", (execution,)).fetchone()
    require(row and (command is None or row["cmd"] == command))
    return row


def renew(db, args, clock):
    require(0 < args.expires_ms - clock <= MAX_LEASE)
    with db:
        updated = db.execute("""UPDATE jobs SET expires=? WHERE id=? AND cmd=?
            AND stop=0 AND phase='running' AND expires>? AND expires<=? AND deadline>=?""",
                             (args.expires_ms, args.exec_id, args.cmd_id, clock, args.expires_ms, args.expires_ms))
        require(updated.rowcount == 1)


def unit(cmd):
    require(re.fullmatch(r"[0-9a-f]{32}", cmd))
    return "taomni-" + cmd + ".service"


def launch(cmd):
    # The manager owns the whole group, including grandchildren after a worker crash.
    subprocess.run(["/usr/bin/systemd-run", "--user", "--quiet", "--service-type=exec",
                    "--unit=" + unit(cmd), "--property=KillMode=control-group",
                    "--property=TimeoutStopSec=3s", "--property=NoNewPrivileges=yes",
                    "--property=RuntimeMaxSec=24h", "--", "/usr/bin/python3", "-I",
                    str(Path(__file__).resolve()), "_worker", cmd], check=True, timeout=5,
                   stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)


def own_group(cmd):
    path = next(line[3:] for line in Path("/proc/self/cgroup").read_text().splitlines()
                if line.startswith("0::"))
    require(path.startswith("/") and Path(path).name == unit(cmd))
    return path


def empty_group(row):
    path = row["cgroup"]
    if not path or not path.startswith("/") or Path(path).name != unit(row["cmd"]):
        return False
    mount = Path("/sys/fs/cgroup")
    require((mount / "cgroup.controllers").is_file() and ".." not in Path(path).parts)
    group = mount / path.lstrip("/")
    try:
        return "populated 0" in (group / "cgroup.events").read_text().splitlines()
    except FileNotFoundError:
        # In unified cgroup v2 a populated cgroup cannot be removed.
        try:
            group.stat()
        except FileNotFoundError:
            return True
        return False


def worker(db, config, cmd):
    group = own_group(cmd)
    proc = None
    with db:
        db.execute("BEGIN IMMEDIATE")
        row = db.execute("SELECT * FROM jobs WHERE cmd=?", (cmd,)).fetchone()
        require(row and row["phase"] == "starting")
        require(row["spec"] == spec(config, row["task"]))
        if row["stop"] or row["expires"] <= now():
            db.execute("UPDATE jobs SET phase='exited',exit_code=125,cgroup=? WHERE cmd=?", (group, cmd))
            return
        try:
            proc = subprocess.Popen(config["tasks"][row["task"]], cwd=config["root"],
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                    stderr=subprocess.DEVNULL, close_fds=True,
                                    env={"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"})
        except OSError:
            db.execute("UPDATE jobs SET phase='failed',exit_code=126,cgroup=? WHERE cmd=?", (group, cmd))
            return
        db.execute("UPDATE jobs SET phase='running',launched=1,cgroup=? WHERE cmd=?", (group, cmd))
    while proc.poll() is None:
        with db:
            db.execute("BEGIN IMMEDIATE")
            current = lookup(db, row["id"], cmd)
            if current["stop"] or current["expires"] <= now():
                db.execute("UPDATE jobs SET stop=1 WHERE cmd=?", (cmd,))
                proc.kill()
                proc.wait(timeout=2)
                break
        time.sleep(0.2)
    with db:
        db.execute("UPDATE jobs SET phase='exited',exit_code=? WHERE cmd=?", (proc.returncode, cmd))


def status(db, args, empty=empty_group):
    row = lookup(db, args.exec_id, args.cmd_id)
    if args.action == "stop":
        with db:
            db.execute("UPDATE jobs SET stop=1 WHERE id=?", (args.exec_id,))
        row = lookup(db, args.exec_id, args.cmd_id)
    if row["phase"] in ("exited", "failed") and row["exit_code"] is not None and empty(row):
        with db:
            db.execute("UPDATE jobs SET phase='reclaimed' WHERE id=?", (args.exec_id,))
        row = lookup(db, args.exec_id, args.cmd_id)
    result = {"remoteCommandId": row["cmd"], "stopped": False, "evidence": "unconfirmed"}
    if row["phase"] == "reclaimed":
        result.update(stopped=True, evidence="worker-exit+cgroup-empty", exitCode=row["exit_code"])
    return result


def execute(db, config, args):
    receipt = {"contract": CONTRACT}
    if args.action == "probe":
        subprocess.run(["/usr/bin/systemctl", "--user", "show", "--property=Version"],
                       stdout=subprocess.DEVNULL, timeout=3, check=True)
        return dict(receipt, ready=True)
    receipt["remoteExecutionId"] = args.exec_id
    if args.action == "start":
        cmd, fresh = reserve(db, args, config, now())
        if fresh:
            launch(cmd)
            for _ in range(40):
                row = lookup(db, args.exec_id, cmd)
                if row["phase"] != "starting":
                    break
                time.sleep(0.05)
            require(row["launched"])
        receipt.update(started=True, remoteCommandId=cmd)
    elif args.action == "renew":
        renew(db, args, now())
        receipt.update(renewed=True, remoteCommandId=args.cmd_id, expiresAtMs=args.expires_ms)
    else:
        receipt.update(status(db, args))
    return receipt


def main():
    os.umask(0o077)
    config = settings()
    STATE.mkdir(parents=True, mode=0o700, exist_ok=True)
    require(not STATE.is_symlink() and STATE.stat().st_uid == os.getuid() and
            STATE.stat().st_mode & 0o077 == 0)
    db = database(STATE / "jobs.sqlite")
    try:
        if len(sys.argv) == 3 and sys.argv[1] == "_worker":
            worker(db, config, sys.argv[2])
        else:
            argv = sys.argv[1:]
            if argv == ["--forced"]:
                executable = str(Path(__file__).resolve())
                trusted(Path(executable))
                argv = forced_command(os.environ.get("SSH_ORIGINAL_COMMAND"), executable)
            print(json.dumps(execute(db, config, parse(argv))))
    finally:
        db.close()


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, sqlite3.Error, subprocess.SubprocessError):
        sys.exit("remote executor unavailable or execution not confirmed")
