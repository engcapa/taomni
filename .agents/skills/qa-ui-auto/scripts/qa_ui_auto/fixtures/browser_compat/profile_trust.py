"""Enroll only an already leased, fresh, disposable Linux comparison profile."""
from __future__ import annotations

import asyncio
import os
from uuid import UUID

from .lab_access import SYSTEM_NAME, nss
from .package import check, ordinary


def follow(case):
    if SYSTEM_NAME != "Linux":
        return
    check(case.number in (3, 4, 5, 17, 18, 26, 27, 33, 34, 35) and case.lab.access.secure and not os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC")
          and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"), "Unexpected trust enrollment")
    lab = case.lab
    data = case.package.home / "data"

    async def watch():
        installed = set()
        while True:
            for base in ("engines", "volatile"):
                for marker in (data / base).glob("*/.cef-owner"):
                    root = marker.parent
                    if root in installed:
                        continue
                    if not marker.exists() or marker.stat().st_size != 36:
                        continue
                    check(root.resolve(strict=True) == root and str(UUID(root.name)) == root.name
                          and ordinary(marker).st_size == 36 and root.stat().st_uid == os.getuid(),
                          "Invalid comparison profile")
                    cache = root / "cef"
                    home = cache / ".home"
                    check(cache.resolve(strict=True) == cache and home.resolve() == home
                          and not os.path.lexists(home / ".pki"), "Expected a new QA root")
                    # The signed engine owner writes its marker before staging
                    # the runtime. Supply only our CA, never a copy of another
                    # profile's database, cookies, keys, or session state.
                    home.mkdir(mode=0o700, exist_ok=True)
                    nss(home, lab.access.cert, lab.access.label)
                    installed.add(root)
            await asyncio.sleep(.035)

    async def guard():
        try:
            await watch()
        except Exception:
            lab.errors.append("profile-scoped trust setup failed")
            raise

    async def launch():
        return asyncio.create_task(guard())

    task = lab.perform(launch())

    async def done():
        task.cancel()
        try:
            await task
        except asyncio.CancelledError:
            pass

    case.stack.callback(lambda: lab.perform(done()))
