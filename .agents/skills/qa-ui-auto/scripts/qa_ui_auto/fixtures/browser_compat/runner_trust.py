"""Preflight narrowly scoped HTTPS fixtures on disposable GitHub images."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import ssl
import subprocess
import sys

from .lab_access import SYSTEM_NAME, certificates, command, hosted
from .package import check

SECURE = {"controlled": (2, 3, 4, 10, 17), "migration": (1,), "media": (5, 18, 26, 27),
          "relay": (19,), "stock": (33, 34, 35)}
MATERIAL = ("test.pem", "cert-1.pem", "key-1.pem", "cert-0.pem", "key-0.pem")


def location():
    group = os.environ.get("QA_GROUP")
    check(hosted() and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC")
          and not os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC") and group in SECURE
          and SYSTEM_NAME in ("Windows", "Darwin"), "Only a disposable HTTPS comparison can prepare trust")
    stamp = "-".join(os.environ[k] for k in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"))
    check(re.fullmatch("[0-9]+-[0-9]+", stamp), "Invalid workflow attempt")
    directory = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True) / f"tao-tls-{stamp}-{group}"
    check(not directory.is_symlink() and directory.resolve() == directory, "Indirect TLS directory")
    return directory, SECURE[group]


def absent_root(error):
    # ctypes exposes the signed Windows LONG on some Python builds.
    return error & 0xffffffff == 0x80092004  # CRYPT_E_NOT_FOUND


def windows_root(der, action):
    # Explicit physical location read by Chromium TrustStoreWin. The personal
    # Root store can prompt on both insertion and deletion. No machine trust,
    # browser policy, verification exception or GUI confirmation is required.
    import ctypes as c
    from ctypes import wintypes as w

    dll = c.WinDLL("crypt32", use_last_error=True)
    ptr = c.c_void_p

    def api(name, result, *types):
        fn = getattr(dll, name)
        fn.argtypes = types
        fn.restype = result
        return fn

    # CERT_STORE_PROV_SYSTEM_REGISTRY_W, CERT_SYSTEM_STORE_CURRENT_USER_GROUP_POLICY
    store = api("CertOpenStore", ptr, ptr, w.DWORD, ptr, w.DWORD, w.LPCWSTR)(
        13, 0, None, 7 << 16, "ROOT")
    if not store:
        raise c.WinError(c.get_last_error())
    try:
        if action == "add":
            # CERT_STORE_ADD_NEW never replaces a certificate.
            if not api("CertAddEncodedCertificateToStore", w.BOOL, ptr, w.DWORD, ptr, w.DWORD,
                       w.DWORD, ptr)(store, 1, der, len(der), 1, None):
                raise c.WinError(c.get_last_error())
            return
        context = api("CertCreateCertificateContext", ptr, w.DWORD, ptr, w.DWORD)(1, der, len(der))
        if not context:
            raise c.WinError(c.get_last_error())
        free = api("CertFreeCertificateContext", w.BOOL, ptr)
        try:
            # CERT_FIND_EXISTING uses issuer and serial. Confirm the complete
            # encoded certificate before removing anything from the store.
            found = api("CertFindCertificateInStore", ptr, ptr, w.DWORD, w.DWORD, w.DWORD,
                        ptr, ptr)(store, 1, 0, 13 << 16, context, None)
            if not found:
                if not absent_root(c.get_last_error()):
                    raise c.WinError(c.get_last_error())
                return False
            try:
                class Head(c.Structure):
                    _fields_ = [("encoding", w.DWORD), ("data", ptr), ("size", w.DWORD)]
                item = Head.from_address(found)
                check(item.size == len(der) and c.string_at(item.data, item.size) == der,
                      "Different certificate has the same issuer and serial")
                if action == "remove":
                    deleted = api("CertDeleteCertificateFromStore", w.BOOL, ptr)(found)
                    found = None  # the delete operation consumes its context
                    if not deleted:
                        raise c.WinError(c.get_last_error())
                return True
            finally:
                if found:
                    free(found)
        finally:
            free(context)
    finally:
        check(api("CertCloseStore", w.BOOL, ptr, w.DWORD)(store, 0), "Temporary root store did not close")


def mac_root(cert, fingerprint, action):
    # User-domain trust settings can open a SecurityAgent dialog even on an
    # unlocked CI login keychain. Limit admin trust to this disposable VM.
    root, numbers = location()
    check(SYSTEM_NAME == "Darwin" and cert in {root / str(n) / "test.pem" for n in numbers}
          and cert.resolve(strict=True) == cert, "Unowned runner certificate")
    store = "/Library/Keychains/System.keychain"
    admin = ("/usr/bin/sudo", "-n", "/usr/bin/security")
    if action == "present":
        return fingerprint in command("/usr/bin/security", "find-certificate", "-a", "-Z", store).upper()
    if action == "add":
        command(*admin, "add-trusted-cert", "-d", "-p", "ssl", "-r", "trustRoot", "-k", store, cert)
        return
    check(action == "remove", "Unexpected macOS certificate operation")
    command(*admin, "remove-trusted-cert", "-d", cert)
    if mac_root(cert, fingerprint, "present"):
        command(*admin, "delete-certificate", "-Z", fingerprint, store)


def trust(cert, action):
    der = ssl.PEM_cert_to_DER_cert(cert.read_text("ascii"))
    if SYSTEM_NAME == "Windows":
        return windows_root(der, action)
    return mac_root(cert, hashlib.sha256(der).hexdigest().upper(), action)


def verify(folder, name):
    # Test system chain validation, including a leaf with the wrong SAN.
    for good in (1, 0):
        cert = folder / f"cert-{good}.pem"
        if SYSTEM_NAME == "Windows":
            # The default client verifies the OS trust chain and SAN together.
            from .tls_probe import probe
            probe(folder, good, name)
        else:
            try:
                command("security", "verify-cert", "-L", "-p", "ssl", "-s", name, "-c", cert)
            except subprocess.CalledProcessError:
                if good:
                    raise
                command("security", "verify-cert", "-L", "-p", "ssl", "-s", "wrong.invalid", "-c", cert)
            else:
                check(good, "macOS accepted the wrong TLS hostname")


def digest(folder):
    return {file: hashlib.sha256((folder / file).read_bytes()).hexdigest() for file in MATERIAL}


def prepare():
    root, cases = location()
    root.mkdir(mode=0o700)
    for number in cases:
        folder = root / str(number)
        folder.mkdir(mode=0o700)
        token = secrets.token_hex(8)
        name = token + ".bv3.example.org"
        cert, _, label, _ = certificates(folder, name)
        check(not trust(cert, "present"), "Unexpected pre-existing root")
        # Only leaf keys are serialized. Keep the receipt outside all artifact
        # directories and register removal before a later check can fail.
        (folder / "identity.json").write_text(json.dumps(dict(token=token, label=label, files=digest(folder))))
        trust(cert, "add")
        check(trust(cert, "present"), "Runner rejected its temporary root")
        verify(folder, name)
        print(f"Case {number} verified the trusted origin and rejected a hostname mismatch")
    (root / "ready").touch(exist_ok=False)


def read(number):
    root, cases = location()
    check(number in cases and (root / "ready").is_file(), "Missing HTTPS runner preparation")
    folder = root / str(number)
    record = json.loads((folder / "identity.json").read_bytes())
    check(folder.resolve() == folder and re.fullmatch("[a-f0-9]{16}", record["token"])
          and digest(folder) == record["files"] and trust(folder / "test.pem", "present"),
          "Missing or replaced HTTPS fixture")
    return folder, record


def cleanup():
    root, cases = location()
    if not root.exists():
        return
    errors = []
    for number in cases:
        folder = root / str(number)
        if not (folder / "identity.json").exists():
            continue
        try:
            cert = folder / "test.pem"
            record = json.loads((folder / "identity.json").read_bytes())
            check(folder.resolve() == folder and hashlib.sha256(cert.read_bytes()).hexdigest()
                  == record["files"]["test.pem"], "Refusing to remove a replaced certificate")
            if trust(cert, "present"):
                trust(cert, "remove")
            check(not trust(cert, "present"), "The temporary root survived removal")
        except Exception as error:
            errors.append(error)
        finally:
            for file in ("key-0.pem", "key-1.pem"):
                (folder / file).unlink(missing_ok=True)
    if errors:
        raise RuntimeError("Failed to remove comparison trust") from errors[0]
    shutil.rmtree(root)
    print("Temporary comparison roots and server keys removed")


if __name__ == "__main__":
    {"prepare": prepare, "cleanup": cleanup}[sys.argv[1]]()
