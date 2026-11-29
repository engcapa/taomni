"""A padded WebM whose declared Segment includes its EBML Void."""


def _size(data: bytes, offset: int) -> tuple[int, int]:
    if offset >= len(data) or data[offset] == 0:
        raise ValueError("Missing EBML size")
    width = 9 - data[offset].bit_length()
    if offset + width > len(data):
        raise ValueError("Truncated EBML size")
    return int.from_bytes(data[offset:offset + width], "big") & ((1 << (7 * width)) - 1), width


def large_webm(source: bytes) -> bytes:
    if not source.startswith(b"\x1a\x45\xdf\xa3"):
        raise ValueError("Expected the pinned EBML WebM fixture")
    header_size, header_width = _size(source, 4)
    segment = 4 + header_width + header_size
    if source[segment:segment + 4] != b"\x18\x53\x80\x67":
        raise ValueError("Expected the WebM Segment after its EBML header")
    offset = segment + 4
    declared, width = _size(source, offset)
    unknown = declared == (1 << (7 * width)) - 1
    if not unknown and offset + width + declared != len(source):
        raise ValueError("WebM Segment does not cover the original fixture")
    # Keep padding inside the Segment. Track and Cue positions relative to its
    # payload stay intact, and an unknown-length Segment keeps that encoding.
    length = 33 * 1024 * 1024
    padding = b"\xec" + (0x10000000 | length).to_bytes(4, "big") + bytes(length)
    if unknown:
        return source + padding
    declared += len(padding)
    output_width = width
    while declared >= (1 << (7 * output_width)) - 1:
        output_width += 1
    if output_width > 8:
        raise ValueError("WebM Segment exceeds its EBML size range")
    encoded = ((1 << (7 * output_width)) | declared).to_bytes(output_width, "big")
    return source[:offset] + encoded + source[offset + width:] + padding
