"""Windows signed production engine protocol. No caller-provided destinations."""
from __future__ import annotations

import hashlib
import json
import secrets
import struct
import time

from candidate import VERSION, bootstrap, require
from engine_protocol import CONTROL_MS, check_candidate, check_child_tokens, check_process_history
from engine_window import loaded_libraries
from origins import Origins
from route_proof import verify_routes
from probe_modes import ENGINE_MODES, ENGINE_RELAY
from service_labels import NETWORK
from startup_policy import check_comparison, check_standard_access
from win_process import LocalPipe
from tab_workload import Workload, footprint, verify_tabs

WIDTH, HEIGHT = 800, 500
PIXELS = WIDTH * HEIGHT * 4
HEADER = struct.Struct("<2sBBIIIIQ")


class Stream:
    """Reassemble only one bounded engine packet at a time."""
    def __init__(self):
        self.data = bytearray()
        self.received = 0

    def parse(self, chunk):
        self.data.extend(chunk)
        while len(self.data) >= 4:
            length = struct.unpack_from("<I", self.data)[0]
            require(5 <= length <= PIXELS + 32, "invalid engine packet size")
            if len(self.data) < length + 4:
                break
            packet = self.data[4:4+length]
            del self.data[:4+length]
            yield struct.unpack_from("<I", packet)[0], bytes(packet[4:])

    def frame(self, payload, *, max_view=1):
        require(len(payload) >= HEADER.size, "truncated engine header")
        magic, version, kind, seq, view, width, height, frame = HEADER.unpack_from(payload)
        require((magic, version) == (b"TB", 1) and seq == self.received + 1 and view <= max_view,
                "invalid production surface sequence")
        self.received = seq
        content = payload[HEADER.size:]
        if kind == 2:
            require(width <= 7 and not height and not frame and len(content) <= 8192,
                    "invalid production navigation")
            return None
        require(kind == 1 and len(content) == PIXELS and view == 1 and frame > 0
                and (width, height) == (WIDTH, HEIGHT), "invalid production paint")
        return frame, content


def wait_ready(job, record, phase, check):
    """Wait only for the initial Job notification and initial module load.

    Never retry an actual census, changed identity, exit or policy error.
    """
    import psutil
    from pathlib import Path
    from job_timeline import open_member, process_status
    from win_process import close

    end = time.monotonic() + 2
    while True:
        check()
        rows = [row.copy() for row in record["jobTimeline"]["processes"]]
        services = [row for row in rows if row.get("service") == NETWORK]
        gpus = [row for row in rows if row.get("role") == "gpu-process"]
        require(len(services) <= 1 and len(gpus) <= 1 and
                all(not {"sampleError", "tokenError", "exitCode", "exitNotice", "openError"}.intersection(row)
                    for row in rows), "unexpected startup Job event")
        if (services and services[0].get("installCapability") is True and
                {row["pid"] for row in rows} == job.members() and
                all("integrityRid" in row for row in rows)):
            if phase == "network":
                return
            if gpus:
                pid = gpus[0]["pid"]
                handle = open_member(job, pid)
                try:
                    require(process_status(handle) is None, "GPU exited before initial check")
                    names = {Path(m.path).name.lower() for m in psutil.Process(pid).memory_maps(grouped=True)}
                    require(not names.intersection({"vk_swiftshader.dll", "d3d10warp.dll", "d3d12warp.dll"}),
                            "software graphics during admission")
                    if {"d3d11.dll", "dxgi.dll"} <= names:
                        return
                finally:
                    close(handle)
        require(time.monotonic() < end, "production admission deadline expired")
        time.sleep(0.01)


class EngineControl:
    def __init__(self, resources, environment, record, output):
        self.record = record
        self.mode = record["mode"]
        require(self.mode in ENGINE_MODES and record.get("cef") == VERSION
                and not {"purpose", "originalImages", "releaseEligible"}.intersection(record),
                "signed CEF 158 engine required")
        self.output = output
        self.pipe = resources.enter_context(LocalPipe())
        self.relay = self.mode == ENGINE_RELAY
        self.origins = Origins(resources, record, self.relay)
        environment.update(self.origins.environment(), TAOMNI_CEF_QA_DATA=self.pipe.nonce)
        self.stream = Stream()
        self.hello = b"H" + secrets.token_bytes(16)
        self.seq = 0
        self.last_frame = 0
        self.tabs = None
        self.phase = "bootstrap"
        self.record["layout"] = "direct"
        self.record["productionFrames"] = {}

    def send(self, surface, payload):
        require(self.pipe.connected and not self.pipe.ended and 1 <= len(payload) < 2048,
                "engine pipe unavailable")
        self.pipe.session(struct.pack("<II", len(payload) + 4, surface) + payload)

    def command(self, kind, **fields):
        self.seq += 1
        self.send(1, json.dumps(dict(kind=kind, sequence=self.seq, viewport=1, **fields)).encode())

    def next_page(self, phase, url):
        self.phase = phase
        self.command("navigate", address=url, revision=1)

    def message(self, surface, packet):
        if self.tabs and (surface > 1 or self.phase == "tabs" and not surface):
            self.tabs.message(surface, packet)
        elif self.phase == "pair":
            require(surface == 0 and packet == self.hello, "engine pairing failed")
            self.phase = "heartbeat"
            self.send(0, b"P")
        elif self.phase == "heartbeat":
            require(surface == 0 and packet == b"P", "engine did not answer heartbeat")
            self.phase = "open"
            self.send(0, b"O" + struct.pack("<I", 1))
        elif self.phase == "open":
            require(surface == 1 and packet == b"open", "production page not opened")
            self.phase = "plain"
            self.command("visibility", width=WIDTH, height=HEIGHT, visible=True)
        elif surface == 0:
            require(self.phase == "closing" and packet == b"Q", "unexpected engine control packet")
            self.phase = "acknowledged"
        else:
            require(surface == 1, "unexpected production surface")
            paint = self.stream.frame(packet)
            if not paint:
                return
            frame, content = paint
            require(frame == self.last_frame + 1, "lost production paint")
            self.last_frame = frame
            if self.phase in {"closing", "acknowledged"}:
                return
            self.command("ack", frame=frame)
            colors = {"plain": b"\x53\x39\x15\xff", "secure": b"\x34\x43\x30\xff"}
            if self.phase not in colors or content != colors[self.phase] * (WIDTH * HEIGHT):
                return
            self.census("fixture" if self.phase == "plain" else "secure")
            self.record["productionFrames"][self.phase] = hashlib.sha256(content).hexdigest()
            (self.output / (self.phase + ".bgra")).write_bytes(content)
            if not self.relay and self.phase == "plain":
                self.phase = "tabs"
                self.tabs = Workload(self.record, self.send, self.census, Stream)
            elif self.relay and self.phase == "plain":
                self.next_page("secure", f"https://localhost:{self.origins.tls}/secure")
            else:
                self.next_page("untrusted", f"https://127.0.0.1:{self.origins.reject}/untrusted")

    def failed_navigation(self):
        if self.phase == "untrusted":
            require("rejected-handshake" in self.origins.events, "missing TLS rejection")
            if self.relay:
                self.next_page("refused", f"http://127.0.0.1:{self.origins.http}/closed")
            else:
                self.next_page("dns", f"http://taomni-dns.invalid:{self.origins.http}/dns")
            return
        require(self.phase == ("refused" if self.relay else "dns"), "unexpected navigation failure")
        self.census("beforeShutdown")
        if self.tabs:
            self.tabs.report["memory"]["afterInput"] = footprint(self.record["beforeShutdown"])
        verify_routes(self.origins.events, self.relay)
        self.phase = "closing"
        self.send(0, b"Q")

    def run(self, job, pipe, runtime, cwd, started, observe):
        record = self.record
        seen = set()

        def check():
            ms = round(1000 * (time.monotonic() - started), 2)
            require(ms < CONTROL_MS, "production engine timed out during " + self.phase)
            return ms

        def census(phase):
            if phase in {"network", "gpu"}:
                wait_ready(job, record, phase, check)
            members = observe(job, runtime, mode=self.mode, cwd=cwd, network_only=phase == "network")
            record[phase] = members
            if phase in {"network", "gpu"}:
                check_child_tokens(members, record["expectedNetworkSid"], lpac=False)
                check_process_history(record, members, lpac=False)
                network = next(item for item in members if item.get("service") == NETWORK)
                require(network.get("isolatedStartup") is True, "unverified engine startup")
                check_standard_access(network)
                if phase == "gpu":
                    check_comparison(record, members)
            else:
                check_candidate(record, members)
                check_comparison(record, members)
            check()

        self.census = census

        def event(line):
            require(line not in seen or line in {"launch renderer", "navigation failed"},
                    "duplicate production event")
            if line == bootstrap(VERSION):
                require(not seen, "unexpected bootstrap")
                self.phase = "network"
            elif line in {"launch gpu", "launch storage", "launch renderer", "launch network"}:
                require(bootstrap(VERSION) in seen and "shutdown" not in seen, "unexpected child launch")
            elif line == "check network":
                require(self.phase == "network" and "launch network" in seen, "unexpected network check")
                census("network")
                pipe.acknowledge(b"N")
                self.phase = "gpu"
            elif line == "check gpu":
                require(self.phase == "gpu" and "launch gpu" in seen, "unexpected GPU check")
                census("gpu")
                record["mapped"] = loaded_libraries(job.pid, runtime)
                if self.relay:
                    pipe.approve_relay(self.origins.auth.ticket)
                else:
                    pipe.acknowledge(b"G")
                self.phase = "handshake"
            elif line.startswith("relay answers "):
                require(self.relay and "closed" in seen and "shutdown" not in seen and
                        "relayAnswers" not in record and line[-1:] in "12345" and
                        line == "relay answers " + line[-1], "invalid relay answer count")
                record["relayAnswers"] = int(line[-1])
                seen.add(line)
                return
            elif line.startswith("tab closed "):
                require(self.phase in {"closing", "acknowledged"} and self.tabs is not None,
                        "unexpected tab shutdown")
                self.tabs.close(line)
                seen.add(line)
                return
            elif line == "navigation failed":
                self.failed_navigation()
            elif line in {"closed", "shutdown"}:
                require(self.phase in {"closing", "acknowledged"}
                        and (line == "closed" or "closed" in seen), "unexpected production shutdown")
            else:
                raise ValueError("unexpected production control event")
            record["events"].append({"event": line, "ms": check()})
            seen.add(line)

        while True:
            check()
            record["phase"] = "engine-" + self.phase
            for line in pipe.receive(job.pid):
                event(line)
            for _ in range(512):
                chunk = self.pipe.receive_bytes(job.pid)
                if self.phase == "handshake" and self.pipe.connected:
                    self.send(0, self.hello)
                    self.phase = "pair"
                if not chunk:
                    break
                for surface, packet in self.stream.parse(chunk):
                    self.message(surface, packet)
            if self.phase == "tabs" and self.tabs.tick():
                self.next_page("untrusted", f"https://127.0.0.1:{self.origins.reject}/untrusted")
            status = job.exit_status()
            if status is not None:
                for line in pipe.receive(job.pid):
                    event(line)
                record["exitCode"] = status
                require(status == 0 and {"shutdown", "closed", "check network", "check gpu"} <= seen
                        and self.phase == "acknowledged" and not self.stream.data,
                        f"unexpected production exit {status:#x} during {self.phase}")
                job.wait_empty()
                verify_routes(record["origins"], self.relay)
                if self.tabs:
                    verify_tabs(self.tabs.report)
                if self.relay:
                    require(record.get("relayAnswers") == record["origins"].count("proxy-challenge"),
                            "wrong relay answer count")
                record["events"].append({"event": "normal-exit", "ms": check()})
                return
            time.sleep(0.003)
