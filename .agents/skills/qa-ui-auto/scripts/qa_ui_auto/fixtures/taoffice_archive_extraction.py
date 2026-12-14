"""Compressible backlog for observing real extraction and its member checkpoints."""
from __future__ import annotations

import hashlib
import io
import zipfile


def archive(first: bytes, *, native: bool) -> tuple[bytes, str]:
    large = b"TaOffice archive extraction fixture.\n" * (786_432 if native else 4_096)
    result = io.BytesIO()
    with zipfile.ZipFile(result, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as bundle:
        bundle.writestr("notes/readme.txt", first, compress_type=zipfile.ZIP_STORED)
        # Keep real member checkpoints available through the progress poll
        # and cancel keystroke even on fast Linux disks. Stay below the
        # viewer's 4096-member limit without inflating the large payload.
        for index in range(1_536 if native else 4):
            bundle.writestr(f"series/file-{index:04}.txt", first)
        for index in range(5):
            bundle.writestr(f"payload/chunk-{index:02}.bin", large)
    return result.getvalue(), hashlib.sha256(large).hexdigest()
