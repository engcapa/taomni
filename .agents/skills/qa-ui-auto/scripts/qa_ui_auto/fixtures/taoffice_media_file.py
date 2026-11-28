"""A valid padded WebM for the native stream/read-budget boundary."""


def large_webm(source: bytes) -> bytes:
    if not source.startswith(b"\x1a\x45\xdf\xa3"):
        raise ValueError("Expected the pinned EBML WebM fixture")
    # EBML Void is legal after the existing media data. Use a four-byte size
    # VINT so its zero-filled payload exceeds the 32 MiB in-memory read budget.
    length = 33 * 1024 * 1024
    return source + b"\xec" + (0x10000000 | length).to_bytes(4, "big") + bytes(length)
