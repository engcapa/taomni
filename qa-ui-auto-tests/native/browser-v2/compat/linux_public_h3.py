"""The single hosted HTTPS/HTTP3 comparison uses fresh user trust and no network lab."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re

import campaign as qa
import chrome
import local_session as seat
from runtime import require

GROUP = "linux-public-h3"
MATRIX = ("public-h3", ("TC-BV2-PUBLIC-004",))
PREFIX = "browser-public-h3-"
PUBLIC = {"TAOMNI_QA_BROWSER_PUBLIC": "1", "TAOMNI_QA_BROWSER_COMPAT": "1"}
STAGE = "TAOMNI_QA_BROWSER_COMPAT_STAGE"
CHROME = "TAOMNI_QA_BROWSER_CHROME"
TRUST = {"SSL_CERT_FILE", "SSL_CERT_DIR", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE",
         "NODE_EXTRA_CA_CERTS", "NSS_DEFAULT_DB_TYPE", "GIT_SSL_CAINFO",
         "CHROME_USER_DATA_DIR", "CHROME_CONFIG_HOME", "CHROMIUM_FLAGS"}


def authorization(env, *, desktop=False):
    # A build may have only the current signed comparison pin. The paired
    # desktop receives the installed artifact, never a build-time pin.
    allowed = {*PUBLIC, STAGE, CHROME, "TAOMNI_QA_BROWSER_DISPLAY" if desktop else qa.PINS["current"]}
    require(env.get("QA_GROUP") == GROUP and all(env.get(k) == v for k, v in PUBLIC.items())
            and not any(k not in allowed for k in env if k.startswith(("TAOMNI_", "QA_BROWSER_RELEASE_")))
            and not any(k.upper() in TRUST or k.upper().endswith("_PROXY") for k in env),
            "Public HTTP/3 requires an isolated public comparison without additional authority or trust")


def isolated(env, home, archive):
    authorization(env)
    require(not env.get("QA_NATIVE_ARTIFACT") and env.get(STAGE) and env.get(CHROME)
            and env.get(qa.PINS["current"]), "Expected a fresh signed public HTTP/3 pair")
    session = seat.isolated(env, home)
    for key in ("GTK_IM_MODULE", "QT_IM_MODULE", "XMODIFIERS"):
        session.pop(key)
    session.update(QA_NATIVE_ARTIFACT=str(archive), TAOMNI_QA_BROWSER_DISPLAY="x11")
    return session


def verify_desktop(env, stage, output):
    authorization(env, desktop=True)
    home = Path(env["HOME"])
    directories = {"TMPDIR": "work", "XDG_RUNTIME_DIR": "run", "XDG_DATA_HOME": "data",
                   "XDG_STATE_HOME": "state", "XDG_CONFIG_HOME": "config", "XDG_CACHE_HOME": "cache"}
    require(env.get("TAOMNI_QA_BROWSER_DISPLAY") == "x11" and home.parent == Path("/tmp")
            and re.fullmatch("bv3-desktop-[a-z0-9_]{8}", home.name)
            and all(env.get(k) == str(home / v) for k, v in directories.items())
            and all(p.resolve(strict=True) == p and p.is_dir() and p.stat().st_uid == os.getuid()
                    and not p.stat().st_mode & 0o077 for p in (home, *(home / v for v in directories.values())))
            and not any(os.path.lexists(home / name) for name in (".pki", "data/pki", ".local/share/pki")),
            "Expected a private HTTP/3 desktop with no enrolled certificates")
    # Bind the reference to the same disposable directory as the signed
    # package. Recheck its receipt and executable after the Core build.
    root = stage.parent / "chrome"
    binary = root / "chrome-linux64/chrome"
    receipt = root / "reference.json"
    require(env.get(CHROME) == str(binary) and os.access(binary, os.X_OK)
            and receipt.resolve(strict=True) == receipt and receipt.is_file()
            and receipt.stat().st_size <= 1024 and receipt.stat().st_nlink == 1
            and receipt.read_bytes() == (output / "chrome-reference.json").read_bytes()
            and json.loads(receipt.read_bytes()) == {
                "version": chrome.VERSION, "platform": "linux64", "archive": chrome.ARCHIVES["linux64"][1],
                "executable": chrome.fingerprint(binary)},
            "Expected the provisioned Linux Chrome reference for this HTTP/3 pair")
