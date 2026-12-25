"""Apple Screen Sharing (RFB 003.889) clipboard wire helpers for vnc_fixture_server.py."""

from __future__ import annotations

import struct
import zlib

MSG_APPLE_CLIPBOARD_FETCH = 0x0B
MSG_APPLE_MISC_STATUS = 0x14
MSG_APPLE_AUTO_PASTEBOARD = 0x15
MSG_APPLE_CLIPBOARD_SEND = 0x1F
MSG_APPLE_VIEWER_INFO = 0x21
MSG_APPLE_EVENT2 = 0x17
EVENT2_SCROLL_WHEEL = 11

MISC_STATUS_CLIPBOARD_CHANGED = 2
MISC_STATUS_HEARTBEAT = 4

UTI_UTF8_PLAIN_TEXT = "public.utf8-plain-text"
UTI_HTML = "public.html"
UTI_RTF = "public.rtf"


def parse_viewer_info_mask(body: bytes) -> tuple[bool, bool]:
    """Return (has_misc_status_0x14, has_clipboard_send_0x1f) from ViewerInfo payload."""
    if len(body) < 32:
        return False, False
    mask = body[-32:]
    has_misc = bool(mask[20 // 8] & (1 << (7 - (20 % 8))))
    has_clip = bool(mask[31 // 8] & (1 << (7 - (31 % 8))))
    return has_misc, has_clip


def build_misc_status(cmd: int) -> bytes:
    """Build an 8-byte 0x14 MiscStatus message (flags=1, cmd=cmd)."""
    return struct.pack(">BBHHH", MSG_APPLE_MISC_STATUS, 0, 4, 1, cmd)


def parse_apple_scroll_wheel(body: bytes) -> dict[str, int]:
    """Parse the 50-byte body of an Apple 0x17 version 1 kind 11 ScrollWheel message.

    Layout after the version and kind words: i16 line deltas x, y, z;
    i32 16.16 line deltas x, y, z; i32 point deltas x, y, z; u32 scroll
    phase; u32 momentum phase; u32 scroll count; u32 flags; u16 x; u16 y.
    """
    if len(body) != 50:
        raise ValueError(f"Apple scroll wheel body must be 50 bytes, got {len(body)}")
    line_x, line_y, line_z = struct.unpack_from(">hhh", body, 0)
    fixed_x, fixed_y, fixed_z = struct.unpack_from(">iii", body, 6)
    point_x, point_y, point_z = struct.unpack_from(">iii", body, 18)
    phase, momentum, count, flags = struct.unpack_from(">IIII", body, 30)
    x, y = struct.unpack_from(">HH", body, 46)
    return {
        "line_x": line_x, "line_y": line_y, "line_z": line_z,
        "fixed_line_x": fixed_x, "fixed_line_y": fixed_y, "fixed_line_z": fixed_z,
        "point_x": point_x, "point_y": point_y, "point_z": point_z,
        "phase": phase, "momentum": momentum, "count": count, "flags": flags,
        "x": x, "y": y,
    }


def build_apple_clipboard_send(text: str) -> bytes:
    """Build a 0x1f ClipboardSend message using Z_SYNC_FLUSH zlib compression."""
    uti = UTI_UTF8_PLAIN_TEXT.encode("utf-8")
    data = text.encode("utf-8")
    raw = (
        struct.pack(">II", 1, len(uti))
        + uti
        + struct.pack(">III", 0, 0, len(data))
        + data
    )
    comp = zlib.compressobj(zlib.Z_DEFAULT_COMPRESSION, zlib.DEFLATED, 15)
    packed = comp.compress(raw) + comp.flush(zlib.Z_SYNC_FLUSH)
    header = struct.pack(">BBBBIII", MSG_APPLE_CLIPBOARD_SEND, 0, 0, 0, 0, len(raw), len(packed))
    return header + packed


def parse_apple_clipboard_payload(payload: bytes) -> tuple[bool, dict[str, str]]:
    """Decompress a Z_SYNC_FLUSH 0x1f payload and extract text/html/rtf flavors."""
    sync_flush = payload.endswith(b"\x00\x00\xff\xff")
    raw = zlib.decompressobj(15).decompress(payload) if payload else b""
    values: dict[str, str] = {}
    if len(raw) < 4:
        return sync_flush, values
    off = 0
    (count,) = struct.unpack_from(">I", raw, off)
    off += 4
    for _ in range(count):
        if off + 4 > len(raw):
            break
        (uti_len,) = struct.unpack_from(">I", raw, off)
        off += 4
        uti = raw[off:off + uti_len].decode("utf-8", "replace")
        off += uti_len
        if off + 8 > len(raw):
            break
        _reserved, alias_count = struct.unpack_from(">II", raw, off)
        off += 8
        for _ in range(alias_count):
            (nlen,) = struct.unpack_from(">I", raw, off)
            off += 4 + nlen
            (vlen,) = struct.unpack_from(">I", raw, off)
            off += 4 + vlen
        if off + 4 > len(raw):
            break
        (dlen,) = struct.unpack_from(">I", raw, off)
        off += 4
        data = raw[off:off + dlen]
        off += dlen
        if uti == UTI_UTF8_PLAIN_TEXT and "text" not in values:
            values["text"] = data.decode("utf-8", "replace")
        elif uti == UTI_HTML and "html" not in values:
            values["html"] = data.decode("utf-8", "replace")
        elif uti == UTI_RTF and "rtf" not in values:
            values["rtf"] = data.decode("utf-8", "replace")
    return sync_flush, values
