"""Capture the owned QA process only. Record no argv, profile paths or file contents."""
import os
import re
import select
import subprocess
import time


class Trace:
    def __init__(self, child, root, report):
        self.child = child
        self.root = root
        self.report = report
        self.start = time.monotonic()
        report["controller"] = os.getpid()
        report["browser"] = child.pid
        report["helpers"] = {}
        self.queue = select.kqueue()

    def sample(self, stream):
        if select.select([stream], [], [], 1.5)[0]:
            return
        out = self.root / 'stack.txt'
        try:
            probe = subprocess.run(['/usr/bin/sample', str(self.child.pid), '1', '20', '-file', out],
                                   capture_output=True, timeout=6)
            self.report['sample'] = probe.returncode
            if out.is_file() and not out.is_symlink():
                stack = out.read_text(errors='replace').split('Call graph:')[-1].split('Binary Images:')[0]
                self.report['stack'] = [line[:300] for line in stack.splitlines() if '/Users/' not in line][:500]
        except (OSError, subprocess.TimeoutExpired):
            self.report['sample'] = 'failed'

    def helpers(self):
        data = subprocess.check_output(['/bin/ps', '-axww', '-o', 'pid=,ppid=,pgid=,command='], timeout=2)
        for line in data.splitlines():
            fields = line.split(None, 3)
            if len(fields) < 4 or str(self.child.pid).encode() not in fields[1:3]:
                continue
            pid = int(fields[0])
            if b'taomni_cef_qa Helper' not in fields[3] or pid in self.report['helpers']:
                continue
            role = re.search(rb'--type=([a-z-]+)', fields[3])
            record = self.report['helpers'][pid] = {'role': role[1].decode() if role else 'unknown'}
            if b'network.mojom.NetworkService' in fields[3]:
                record['role'] = 'network'
            if b'storage.mojom.StorageService' in fields[3]:
                record['role'] = 'storage'
            try:
                self.queue.control([select.kevent(pid, filter=select.KQ_FILTER_PROC,
                                    flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
                                    fflags=select.KQ_NOTE_EXIT | 0x04000000)], 0, 0)
            except OSError as e:
                record['error'] = e.errno

    def finish(self):
        for event in self.queue.control([], 64, 0):
            row = self.report['helpers'][event.ident]
            row['raw'] = event.data
            row['flags'] = hex(event.fflags)
            if event.fflags & 0x04000000:
                row['status'] = os.waitstatus_to_exitcode(event.data)
        self.queue.close()
        self.report['elapsed'] = time.monotonic() - self.start
