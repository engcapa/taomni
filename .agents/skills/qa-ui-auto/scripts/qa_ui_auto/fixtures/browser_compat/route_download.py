"""Observe an actual interrupted response, not a fabricated client checkpoint."""
import asyncio
import base64
import hashlib
import re
import time

from .monitor import until
from .package import check, obj, ordinary

BLOCK = bytes(range(256)) * 256
SIZE = 8 * 1024 * 1024
TOTAL = hashlib.sha256(BLOCK * (SIZE // len(BLOCK))).digest()
TAG = '"bv3-immutable-v1"'
DIGEST = "sha-256=:" + base64.b64encode(TOTAL).decode("ascii") + ":"


class Payload:
    def __init__(self, case):
        self.case = case
        self.events = []
        self.active = set()
        self.bad_range = False
        self.finished = False
        for endpoint in ("artifact", "artifact-bad", "artifact-cancel"):
            case.lab.extensions[endpoint] = self.get
        case.payload = self

    async def get(self, request, route):
        from aiohttp import web
        check(request.method == "GET" and not request.query_string and not request.cookies and
              "Authorization" not in request.headers and "Proxy-Authorization" not in request.headers,
              "Unexpected download request authority")
        segment = request.headers.get("Range")
        validator = request.headers.get("If-Range")
        headers = {"Content-Type": "application/octet-stream", "Content-Digest": DIGEST,
                   "Content-Disposition": 'attachment; filename="tao-qa.bin"',
                   "Cache-Control": "public, immutable", "ETag": TAG, "Accept-Ranges": "bytes"}
        first = 0
        if segment is not None:
            match = re.fullmatch("bytes=([1-9][0-9]{0,7})-", segment)
            check(match and validator == TAG and int(match[1]) < SIZE, "Invalid Range or If-Range")
            first = int(match[1])
            actual = first + int(self.bad_range)
            headers["Content-Range"] = f"bytes {actual}-{SIZE-1}/{SIZE}"
        else:
            check(not validator, "A validator without a byte range")
        headers["Content-Length"] = str(SIZE - first)
        reply = web.StreamResponse(status=206 if first else 200, headers=headers)
        index = len(self.events)
        self.events.append(dict(route=route, first=first, mismatched=bool(first and self.bad_range)))
        self.active.add(index)
        try:
            await reply.prepare(request)
            total = first
            while total < SIZE:
                if first == 0 and total >= SIZE // 2:
                    # Keep the transfer open until the page is revoked or the user cancels.
                    async with asyncio.timeout(180):
                        while request.transport and not request.transport.is_closing():
                            await asyncio.sleep(.06)
                    raise ConnectionResetError()
                offset = total % len(BLOCK)
                await reply.write(BLOCK[offset:])
                total += len(BLOCK) - offset
                await asyncio.sleep(.007 if first else .05)
            await reply.write_eof()
            self.finished = True
            return reply
        finally:
            self.active.discard(index)

    def files(self):
        return self.case.package.home / "data/downloads-v1"

    def partial(self):
        paths = list(self.files().glob("*/*.json"))
        if not paths:
            return None
        check(len(paths) == 1, "More than one checkpoint for one artifact")
        journal, = paths
        data = obj(journal)
        count = data["received"]
        if count < 2 * 1024 * 1024:
            return None
        path = journal.with_suffix(".part")
        check(journal.parent.name == obj(self.case.package.preferences())["profile"]["defaultId"]
              and self.case.lab.token.encode("ascii") not in journal.read_bytes()
              and count <= SIZE // 2 and data["total"] == SIZE and data["tag"] == TAG
              and bytes(data["checksum"]) == TOTAL and ordinary(path).st_size >= count,
              "Unbound or insufficient download checkpoint")
        with path.open("rb") as handle:
            digest = hashlib.sha256(handle.read(count)).digest()
        prefix = (BLOCK * (count // len(BLOCK) + 1))[:count]
        check(digest == hashlib.sha256(prefix).digest() == bytes(data["prefix"]),
              "Downloaded prefix is not the original file")
        return count

    def transfer(self, ctx):
        def available():
            return ctx.session.execute("""
              const rows = Array.from(document.querySelectorAll('[data-testid=bv2-transfer]'))
                .filter(e=>e.getClientRects().length);
              if (rows.length !== 1) return null;
              const row = rows[0];
              const owner = row.closest('[data-testid=bv2-control]');
              return {phase:row.dataset.phase,text:row.textContent,
                ready:owner?.dataset.engine === 'ready' && !owner.querySelector('[data-testid=bv2-gate]')};
            """)
        return until(available, "The active Downloads panel does not own exactly one action", 6)

    def begin(self, ctx):
        self.finished = False
        self.index = len(self.events)
        self.case.input.page(ctx, 222, 235)
        until(lambda: self.index in self.active and any(self.files().glob("*/*.part")),
              "The trusted click did not start a supervised download", 15)
        return {"pointer": True, "expected": self.index+1}

    def checkpoint(self, ctx, route):
        row = self.transfer(ctx)
        check(row["phase"] == "receiving" and f"/ {SIZE} B" in row["text"] and "%" in row["text"],
              "Missing live task, total or percentage")
        count = until(self.partial, "No verified range checkpoint during real CEF reception", 30)
        check(self.events[self.index:] == [dict(route=route, first=0, mismatched=False)]
              and self.active == {self.index}, "A download used an unexpected path, ended or duplicated")
        return {"atLeast": count, "total": SIZE, "route": route}

    def suspended(self, ctx):
        until(lambda: not self.active, "A disconnected page kept the legacy transfer open", 15)
        row = self.transfer(ctx)
        check(row["ready"] is True, "The paused download belongs to an unavailable browser profile")
        self.resume_at = self.partial()
        check(row["phase"] == "paused" and f"{self.resume_at} B" in row["text"]
              and self.resume_at > 0 and not self.finished, "Partial bytes did not survive route change")
        time.sleep(.35)
        check(len(self.events) == self.index+1, "A route change automatically resumed a download")
        return {"paused": True, "profileReady": True, "offset": self.resume_at, "oldConnections": 0}

    def check_range(self, ctx, route, *, mismatch=False):
        until(lambda: not self.active, "The resumed response has not closed", 12)
        row = self.transfer(ctx)
        check(self.events[self.index+1:] == [dict(route=route, first=self.resume_at, mismatched=mismatch)],
              "The new worker repeated the original response or requested a different prefix")
        if mismatch:
            check(row["phase"] == "failed" and "cannot be reused" in row["text"]
                  and all(ordinary(file).st_size <= self.resume_at for file in self.files().glob("*/*.part")),
                  "A mismatched Content-Range was appended or not reported")
        else:
            parts = list(self.files().glob("*/*.part"))
            check(self.finished and row["phase"] == "ready" and "100%" in row["text"] and len(parts) == 1
                  and ordinary(parts[0]).st_size == SIZE and hashlib.sha256(parts[0].read_bytes()).digest() == TOTAL
                  and not list(self.files().glob("*/*.json")), "The completed bytes or digest differ")
        return {"route": route, "rangeStart": self.resume_at, "ifRangeVerified": True,
                "rejected": mismatch, "verifiedBytes": 0 if mismatch else SIZE}

    def clear(self):
        until(lambda: not self.active and not any(f.is_file() for f in self.files().rglob("*")),
              "Cancellation left traffic, a checkpoint or staged data", 15)
        self.bad_range = True
        return {"temporaryFiles": 0, "openResponses": 0}
