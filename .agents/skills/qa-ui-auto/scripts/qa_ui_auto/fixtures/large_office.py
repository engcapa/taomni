"""Expand a referenced PNG in a real DOCX to produce an exact file-open boundary."""
import io
import shutil
import struct
import zlib
from zipfile import ZipFile


def create(source, reference, destination, size=128 << 20):
    part = "word/media/image2.png"
    with ZipFile(source) as original:
        def write(file, padding):
            with ZipFile(file, "w") as out:
                for name in original.namelist():
                    data = original.read(name)
                    if name != part:
                        out.writestr(name, data, original.getinfo(name).compress_type)
                        continue
                    with out.open(name, "w") as image:
                        image.write(data[:-12])
                        # Valid private ancillary PNG chunks before IEND. Each chunk is
                        # small enough for common readers to skip without a large allocation.
                        remaining = padding
                        while remaining:
                            length = min(1 << 20, remaining - 12)
                            if 0 < remaining - length - 12 < 12:
                                length -= 12
                            chunk = b"taOm" + bytes(length)
                            image.write(struct.pack(">I", length))
                            image.write(chunk)
                            image.write(struct.pack(">I", zlib.crc32(chunk)))
                            remaining -= length + 12
                        image.write(data[-12:])
        baseline = io.BytesIO()
        write(baseline, 0)
        write(reference, size - baseline.tell())
    if reference.stat().st_size != size:
        raise ValueError("Unexpected large DOCX fixture size")
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(reference, destination)
