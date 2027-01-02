"""Independent Win32 profile, process and token checks for signed comparisons."""
from __future__ import annotations

import ctypes as ct
from ctypes import wintypes as wt
from dataclasses import dataclass
from pathlib import Path
import re
import stat
import uuid

from .package import check, obj, ordinary


class FileInfo(ct.Structure):
    _fields_ = [
        ("attributes", wt.DWORD), ("creation", wt.FILETIME), ("access", wt.FILETIME),
        ("written", wt.FILETIME), ("volume", wt.DWORD), ("high", wt.DWORD), ("low", wt.DWORD),
        ("links", wt.DWORD), ("index_high", wt.DWORD), ("index_low", wt.DWORD),
    ]


def kernel():
    api = ct.WinDLL("kernel32", use_last_error=True)
    api.CloseHandle.argtypes = [wt.HANDLE]
    api.CloseHandle.restype = wt.BOOL
    return api


def file_key(path: Path, directory: bool):
    check(path.resolve(strict=True) == path, "Indirect Windows runtime owner")
    api = kernel()
    api.CreateFileW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, wt.LPVOID, wt.DWORD, wt.DWORD, wt.HANDLE]
    api.CreateFileW.restype = wt.HANDLE
    api.GetFileInformationByHandle.argtypes = [wt.HANDLE, ct.POINTER(FileInfo)]
    api.GetFileInformationByHandle.restype = wt.BOOL
    # Query attributes only. The owner marker is locked against data reads.
    # FILE_FLAG_OPEN_REPARSE_POINT prevents following a substituted target.
    handle = api.CreateFileW(str(path), 0x80, 7, None, 3, 0x02200000, None)
    check(handle and handle != ct.c_void_p(-1).value, "Could not pin the Windows owner")
    try:
        info = FileInfo()
        check(api.GetFileInformationByHandle(handle, ct.byref(info))
              and not info.attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
              and bool(info.attributes & stat.FILE_ATTRIBUTE_DIRECTORY) == directory
              and (directory or info.links == 1 and info.high == 0 and info.low == 36)
              and (info.index_low or info.index_high), "Unrecognized Windows owner identity")
        return dict(volume=info.volume, index=[info.index_high, info.index_low],
                    created=[info.creation.dwHighDateTime, info.creation.dwLowDateTime])
    finally:
        api.CloseHandle(handle)


def bind(root, roots, expected_generation):
    """Match the live Job to exactly one locked profile using native file IDs."""
    record_path = root / ".taomni-runtime-owner"
    check(ordinary(record_path).st_size <= 1024, "Unbounded Windows runtime owner")
    record = obj(record_path)
    check(record.keys() == {"owner", "marker", "base", "launch", "generation", "container"}
          and record["generation"] == expected_generation
          and isinstance(record["owner"], str)
          and re.fullmatch(r"[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}",
                           record["owner"])
          and root.name == "TaomniCefQA-" + uuid.UUID(record["owner"]).hex
          and record["base"] == file_key(root, True)
          and record["launch"] == file_key(root / "launch", True),
          "Replaced or unrelated Windows runtime")
    matches = [key for key, (directory, _) in roots.items()
               if file_key(directory / ".cef-owner", False) == record["marker"]]
    check(len(matches) == 1, "The Windows Job does not match a unique live profile")
    return matches[0]


@dataclass(frozen=True, repr=False)
class Token:
    # No principal, process ID or token material is emitted in evidence.
    user: bytes
    logon: bytes
    session: int
    level: int
    elevated: bool
    container: bool
    restricted: bool
    ui_access: bool


def read_token(proc):
    api = kernel()
    security = ct.WinDLL("advapi32", use_last_error=True)
    api.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
    api.OpenProcess.restype = wt.HANDLE
    api.WaitForSingleObject.argtypes = [wt.HANDLE, wt.DWORD]
    api.WaitForSingleObject.restype = wt.DWORD
    security.OpenProcessToken.argtypes = [wt.HANDLE, wt.DWORD, ct.POINTER(wt.HANDLE)]
    security.OpenProcessToken.restype = wt.BOOL
    security.GetTokenInformation.argtypes = [wt.HANDLE, ct.c_int, wt.LPVOID, wt.DWORD, ct.POINTER(wt.DWORD)]
    security.GetTokenInformation.restype = wt.BOOL
    security.IsTokenRestricted.argtypes = [wt.HANDLE]
    security.IsTokenRestricted.restype = wt.BOOL
    security.IsValidSid.argtypes = [wt.LPVOID]
    security.IsValidSid.restype = wt.BOOL
    security.GetLengthSid.argtypes = [wt.LPVOID]
    security.GetLengthSid.restype = wt.DWORD
    handle = api.OpenProcess(0x101000, False, proc.pid)  # SYNCHRONIZE | QUERY_LIMITED_INFORMATION
    check(handle, "Could not pin browser process identity")
    token = wt.HANDLE()

    def info(kind, minimum):
        storage, count = ct.create_string_buffer(2048), wt.DWORD()
        check(security.GetTokenInformation(token, kind, storage, len(storage), ct.byref(count))
              and minimum <= count.value <= len(storage), "Incomplete Windows token observation")
        return storage, count.value

    def number(kind):
        data, _ = info(kind, 4)
        return int.from_bytes(data.raw[:4], "little")

    def sid(kind):
        data, size = info(kind, ct.sizeof(wt.LPVOID))
        address = wt.LPVOID.from_buffer(data).value
        begin = ct.addressof(data)
        check(address and begin <= address <= begin + size - 8,
              "Token SID outside the Windows API result")
        length = 8 + 4 * ct.c_ubyte.from_address(address + 1).value
        check(12 <= length <= 68 and address + length <= begin + size
              and security.IsValidSid(address) and security.GetLengthSid(address) == length,
              "Invalid Windows token SID")
        return ct.string_at(address, length)

    try:
        check(security.OpenProcessToken(handle, 8, ct.byref(token)), "No token query access")
        level = sid(25)  # TokenIntegrityLevel
        check(level[:8] == b"\x01\x01\0\0\0\0\0\x10", "Unexpected integrity authority")
        stats, _ = info(10, 16)
        result = Token(sid(1), stats.raw[8:16], number(12), int.from_bytes(level[8:], "little"),
                       bool(number(20)), bool(number(29)), bool(security.IsTokenRestricted(token)),
                       bool(number(26)))
        check(api.WaitForSingleObject(handle, 0) == 258 and proc.is_running(),
              "Browser changed identity during token sampling")
        return result
    finally:
        if token.value:
            api.CloseHandle(token)
        api.CloseHandle(handle)


def evidence(token, host, role, diagnostic):
    check(token.session == host.session and token.session > 0, "Unexpected Windows desktop session")
    if diagnostic:
        check(role in {"browser", "network", "renderer", "gpu", "storage"}
              and token == host and not (token.restricted or token.container or token.ui_access)
              and (token.level, token.elevated) in {(8192, False), (12288, True)},
              "The diagnostic did not use the launcher's exact interactive logon")
        return "interactive-unsandboxed"
    if role == "browser":
        check(token == host, "The engine changed the browser owner's token")
        return "browser-owner"
    if role == "network":
        check(token.container and token.level <= 4096, "Missing Windows network AppContainer")
        return "low-appcontainer"
    ceiling = 4096 if role in {"gpu", "audio", "video"} else 0
    check(role in {"gpu", "audio", "video", "storage", "renderer"}
          and not token.container and token.restricted and token.level <= ceiling,
          "Missing restricted child token")
    return "restricted"


class ExitWitness:
    """Hold the original kernel process object until the orderly-exit check."""

    def __init__(self, proc, image):
        from native_windows_shutdown import Process
        import weakref

        self.handle = Process(proc.pid, "signed browser")
        self.release = weakref.finalize(self, self.handle.close)
        try:
            # Windows FILETIME counts 100 ns ticks since 1601. psutil reports
            # seconds since the Unix epoch, rounded to a floating-point value.
            birth = self.handle.created / 10_000_000 - 11_644_473_600
            check(abs(proc.create_time() - birth) < .001 and proc.is_running()
                  and self.handle.exit_code(0) is None
                  and Path(self.handle.image).resolve(strict=True) == image,
                  "Browser identity changed before exit observation")
        except BaseException:
            self.release()
            raise

    def normal(self):
        try:
            check(self.release.alive and self.handle.exit_code(0) == 0,
                  "The original Windows engine did not exit normally")
        finally:
            self.release()


def confirmed_exits(witnesses, trees):
    check(trees and witnesses.keys() == trees.keys()
          and all(roles["browser"] == 1 for roles in trees.values()),
          "A Windows engine lacks an unambiguous exit witness")
    for witness in witnesses.values():
        witness.normal()
    return {"windowsExit": {"observed": len(witnesses), "exitCode": 0}}
