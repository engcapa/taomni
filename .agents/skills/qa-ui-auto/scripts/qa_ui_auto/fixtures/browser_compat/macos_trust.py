"""One constrained HTTPS authority for the disposable profiles in a macOS case.

Closing the last admin trust entry on a hosted Mac can require GUI approval.
Keep the authority out of Keychain. Both signed CEF and the independent CfT
process use Chromium's normal verifier and per-profile constrained CA list.
"""
from __future__ import annotations

import asyncio
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import ssl
import stat
import tempfile
from uuid import UUID

from ...steps import StepError
from .lab_access import IP, V6
from .package import check, obj, ordinary, read

FILE = "comparison-anchor.json"
KEY = "ca_certificates_with_constraints"


def policy(cert, name):
    check(re.fullmatch(r"[a-f0-9]{16}\.bv3\.example\.org", name), "Unexpected temporary comparison DNS name")
    der = ssl.PEM_cert_to_DER_cert(read(cert, 4096).decode("ascii"))
    # wrong.invalid is the SAN on the negative-control leaf. Permit that
    # leaf to chain to our root so hostname verification must still fail.
    return [{"certificate": base64.b64encode(der).decode("ascii"),
             "constraints": {"permitted_dns_names": [name, "wrong.invalid"],
                             "permitted_cidrs": [IP + "/32", V6 + "/128"]}}]


def store(cert, digest, action, command):
    """Prepare or retire a case-local recipe. Never change system or login trust."""
    der = ssl.PEM_cert_to_DER_cert(read(cert, 4096).decode("ascii"))
    check(hashlib.sha256(der).hexdigest().upper() == digest, "Mismatched macOS comparison certificate")
    inventory = command("/usr/bin/security", "find-certificate", "-a", "-Z", "/Library/Keychains/System.keychain")
    check(digest not in inventory.upper(), "The comparison certificate exists outside the disposable profiles")
    file = cert.parent / FILE
    if action == "present" and not os.path.lexists(file):
        return False
    record = obj(cert.parent / "identity.json")
    check(hashlib.sha256(read(cert, 4096)).hexdigest() == record["files"]["test.pem"],
          "Refusing a substituted comparison root")
    expected = policy(cert, record["token"] + ".bv3.example.org")
    if action == "add":
        with file.open("x", encoding="ascii") as out:
            json.dump(expected, out)
    check(json.loads(read(file, 8192)) == expected, "macOS comparison anchor changed")
    if action == "remove":
        file.unlink()
        check(not os.path.lexists(file), "Comparison anchor survived cleanup")
    else:
        check(action in ("add", "present"), "Unexpected macOS comparison root operation")
    return True


def directory(path):
    info = path.lstat()
    check(stat.S_ISDIR(info.st_mode) and not info.st_mode & 0o022 and info.st_uid == os.getuid()
          and path.resolve(strict=True) == path, "Indirect or unowned comparison profile")
    return info.st_dev, info.st_ino


def seed(case):
    access = case.lab.access
    from .runner_trust import read as prepared
    folder, record = prepared(case.number)
    check(access.secure and folder / "test.pem" == access.cert and access.token == record["token"],
          "Different macOS comparison case")
    return policy(access.cert, access.name)


def inspect(file, anchor):
    raw = read(file)
    settings = json.loads(raw)
    check(ordinary(file).st_uid == os.getuid() and settings.get("certificates", {}).get(KEY) == anchor,
          "Missing or replaced profile-local authority")
    return raw


def install(profile, anchor):
    key = directory(profile)
    check(not any(profile.iterdir()), "Refusing an existing Chromium profile")
    file = profile / "Preferences"
    with file.open("x", encoding="ascii") as out:
        os.fchmod(out.fileno(), 0o600)
        json.dump({"certificates": {KEY: anchor}}, out)
    inspect(file, anchor)
    check(directory(profile) == key, "Profile changed during enrollment")
    return key


def reference(case, scratch):
    check(case.number in (3, 4, 5, 35) and scratch.name.startswith("bv3-chrome-")
          and scratch.parent == Path(tempfile.gettempdir()).resolve(), "Unowned Chrome authority")
    directory(scratch)
    check(not any(scratch.iterdir()), "Chrome reference profile not empty")
    profile = scratch / "profile/Default"
    profile.mkdir(parents=True, mode=0o700)
    install(profile, seed(case))

    def retired():
        check(not os.path.lexists(scratch), "A reference profile retained comparison trust")
    case.stack.callback(retired)


def canonical(value):
    result = UUID(value)
    check(result.version == 4 and str(result) == value, "Malformed comparison profile identifier")
    return value


def leased(data, marker):
    """Match Root::claim, Owners::acquire and Temporary::create before any write."""
    owner = marker.parent
    info = ordinary(marker)
    if info.st_size != 36:
        return None  # Claim writes and syncs its nonce after creating the marker.
    import fcntl
    check(info.st_uid == os.getuid() and not info.st_mode & 0o077, "Unowned browser lease")
    # Root::claim uses File::try_lock and only then writes the UUID. A
    # stale marker from a failed engine is not a live, exclusive lease.
    with os.fdopen(os.open(marker, os.O_RDONLY | os.O_NOFOLLOW), "rb") as stream:
        check(os.path.samestat(info, os.fstat(stream.fileno())), "Browser lease replaced")
        try:
            fcntl.flock(stream, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except BlockingIOError:
            nonce = canonical(stream.read(37).decode("ascii"))
        else:
            check(False, "Browser lease is not held")
    root_key = directory(owner)
    cache = owner / "cef"
    directory(cache)
    if owner == data:
        identity = canonical(json.loads(read(data / ".cef-primary.json", 64)))
    elif owner.parent == data / "engines":
        identity = canonical(owner.name)
        check(not os.path.lexists(owner / ".v2-cache"), "Cannot seed a borrowed V2 cache")
    else:
        proof = obj(owner / ".temporary-owner.json")
        check(owner.parent == data / "volatile" and proof["schema"] == 1
              and proof["launch"] == canonical(owner.name) and proof["directory"] == list(root_key)
              and canonical(proof["generation"]) == obj(data.parents[2] / ".profile-state.json")["generation"],
              "Unowned private comparison profile")
        # The off-the-record CefRequestContext derives its verifier from
        # this launch's own primary profile. Never touch a persistent Default.
        identity = "Default"
    return cache / identity, nonce


def clear(profile, key, anchor):
    owner = profile.parent.parent
    check(not os.path.lexists(owner / ".cef-owner"), "A trust-bearing profile is still leased")
    if profile.name == "Default":
        check(not os.path.lexists(owner), "A private trust-bearing profile survived")
        return
    check(directory(profile) == key, "An enrolled profile changed")
    file = profile / "Preferences"
    old = inspect(file, anchor)
    settings = json.loads(old)
    del settings["certificates"][KEY]
    if not settings["certificates"]:
        del settings["certificates"]
    # Chromium adds unrelated preferences on shutdown. Remove precisely
    # the entry previously verified, preserving all other fields.
    with tempfile.NamedTemporaryFile(dir=profile, delete=False, mode="w", encoding="ascii") as out:
        tmp = Path(out.name)
        json.dump(settings, out)
    try:
        check(not os.path.lexists(owner / ".cef-owner") and directory(profile) == key
              and read(file) == old, "Profile changed before temporary trust removal")
        os.replace(tmp, file)
    finally:
        tmp.unlink(missing_ok=True)
    check(obj(file) == settings and KEY not in settings.get("certificates", {}),
          "Scoped profile authority survived cleanup")


class Enrollments:
    def __init__(self, data, anchor):
        self.data = data
        self.anchor = anchor
        self.claims = {}
        self.profiles = {}

    def enroll(self, marker):
        lease = leased(self.data, marker)
        if not lease:
            return
        profile, nonce = lease
        if self.claims.get(marker) == nonce:
            return
        if profile in self.profiles:
            check(self.profiles[profile] == directory(profile), "Reopened profile changed ownership")
            inspect(profile / "Preferences", self.anchor)
        else:
            if profile.name == "Default":
                profile.mkdir(mode=0o700)
            elif not profile.exists():
                return  # Context::context has yet to create the identity cache.
            check(leased(self.data, marker) == lease, "Lease changed before profile enrollment")
            self.profiles[profile] = install(profile, self.anchor)
        self.claims[marker] = nonce

    def scan(self):
        for pattern in (".cef-owner", "engines/*/.cef-owner", "volatile/*/.cef-owner"):
            for marker in self.data.glob(pattern):
                try:
                    self.enroll(marker)
                except FileNotFoundError:
                    if os.path.lexists(marker):
                        raise

    def retire(self):
        errors = []
        for profile, key in self.profiles.items():
            try:
                clear(profile, key, self.anchor)
            except Exception as error:
                errors.append(error)
        if errors:
            raise RuntimeError("Failed to retire a scoped macOS comparison authority") from errors[0]


def rejection(error):
    # A missing lock *after* seeding can be the result of a failed engine,
    # even for an HTTP first page. Do not publish arbitrary exception text.
    if isinstance(error, StepError):
        return {
            "Browser lease is not held": "unlocked",
            "Unowned browser lease": "ownership",
            "Browser lease replaced": "replaced",
            "Indirect or unowned comparison profile": "directory",
            "Refusing an existing Chromium profile": "nonempty",
            "Lease changed before profile enrollment": "changed",
            "Missing or replaced profile-local authority": "authority",
            "A trust-bearing profile is still leased": "leased",
            "A private trust-bearing profile survived": "private",
        }.get(str(error), "rejected")
    if isinstance(error, FileNotFoundError):
        return "missing"
    if isinstance(error, OSError):
        return "io"
    return "unexpected"


def follow(case):
    lab = case.lab
    data = case.package.home / "data"
    check(case.package.profile.name == "com.taomni.app.qa"
          and data == case.package.profile / "plugins/tao-browser/data" and data.resolve() == data
          and not os.path.lexists(data / "cef"), "Expected the fresh signed QA install before launch")
    state = Enrollments(data, seed(case))

    def report(operation, error):
        case.record("macos-https-rejected", {"operation": operation, "reason": rejection(error),
                                            "profiles": len(state.profiles), "claims": len(state.claims)})

    async def watch():
        try:
            while True:
                state.scan()
                await asyncio.sleep(.035)
        except Exception as error:
            lab.errors.append("macOS profile-scoped trust setup failed")
            report("watch", error)
            raise

    async def start():
        return asyncio.create_task(watch())

    task = lab.perform(start())

    async def done():
        task.cancel()
        try:
            await task
        except asyncio.CancelledError:
            pass
        finally:
            try:
                state.retire()
            except Exception as error:
                report("retire", error.__cause__ or error)
                raise
        try:
            check(state.profiles, "No leased CEF profile received case-scoped trust")
            check(seed(case) == state.anchor, "Temporary comparison issuer changed during the session")
        except Exception as error:
            report("verify", error)
            raise
        case.record("macos-https", {"profiles": len(state.profiles),
                                    "private": sum(p.name == "Default" for p in state.profiles),
                                    "retired": True, "issuerInSystemKeychain": False})

    case.stack.callback(lambda: lab.perform(done()))
