"""Inert Weston client calibration. Only the real controller can perform a launch."""
from __future__ import annotations

import json
from pathlib import Path
import select
import socket
import subprocess
import time

import weston_live


def read():
    # Run in a fresh user, network and PID namespace. No display connection,
    # runtime mount, test executable or installation is available to the reader.
    with socket.socket(fileno=0) as channel:
        print("ready", flush=True)
        packets = []
        while len(packets) <= weston_live.MAX_FRAMES:
            if not select.select([channel], [], [], 15)[0]:
                break
            packets.extend(weston_live.read_queue(channel))
            if packets and packets[-1] == "calibration-end":
                print(json.dumps([packets[:-1], time.monotonic_ns()]))
                return
    raise ValueError("incomplete calibration")


def calibrate(monitor, command, environment, reference, base):
    from distribution import require
    from weston_evidence import WHITE, settled_from

    here = Path(__file__).resolve().parent
    mounts = []
    for name in ("weston_calibration.py", "weston_live.py", "control_channels.py"):
        mounts.extend(["--ro-bind", str(here / name), "/probe/" + name])
    checker = [*base, "--cap-drop", "ALL", *mounts,
               "/usr/bin/python3", "-B", "-S", "/probe/weston_calibration.py"]

    writer, reader = weston_live.pair()
    with (writer, reader, subprocess.Popen(
            checker, stdin=reader, stdout=subprocess.PIPE, env=environment) as consumer):
        reader.close()
        start = time.monotonic_ns()
        monitor.writer = writer

        def check_stream():
            # Recording is complete and the test surface is still alive. The
            # calibration cannot provide any CEF owner or permission evidence.
            rows = monitor.record["frames"]
            done = b"calibration-end"
            require(writer.send(done) == len(done), "missing calibration delimiter")
            output, _ = consumer.communicate(timeout=5)
            require(consumer.returncode == 0, "calibration reader failed")
            packets, checked = json.loads(output)
            require(packets == [weston_live.packet(row) for row in rows], "changed frame channel")
            # Only the independent test client allows settling time. The CEF
            # controller always checks every packet from the beginning.
            fade = settled_from(rows, reference)
            recent = packets[fade:]
            require(len(recent) >= 3, "incomplete live reference")
            print("Live reference", len(recent), "age ms",
                  (checked - rows[-1]["monotonicNs"]) // 1_000_000, flush=True)
            owner = rows[0]["local"], rows[0]["start"]
            if reference == WHITE:
                proof = weston_live.prove(recent, owner, start, checked)
                require(proof["fresh"] == len(recent), "missing recent seat frames")
            else:
                require(all(record.endswith("/refused") for record in recent), "accepted altered frame")
                try:
                    weston_live.prove(recent, owner, start, checked)
                except ValueError:
                    return
                raise ValueError("accepted non-white output")

        try:
            require(select.select([consumer.stdout], [], [], 5)[0]
                    and consumer.stdout.readline() == b"ready\n", "calibration reader unavailable")
            return monitor.run(command, environment, timeout=15, client=True, reference=reference,
                               verify=check_stream)
        finally:
            monitor.writer = None
            if consumer.poll() is None:
                consumer.kill()
                consumer.wait()


if __name__ == "__main__":
    read()
