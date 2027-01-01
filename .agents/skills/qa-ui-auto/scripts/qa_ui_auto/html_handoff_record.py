"""Pin the receiver's own evidence for one Linux native case; never choose a file from the step."""
import os
from pathlib import Path
import stat
from typing import BinaryIO

from .html_handoff_receiver import CASE, NAME
from .steps import StepError


class OwnedRecord:
    def __init__(self, case: Path, stream: BinaryIO):
        self.case = case
        self.directory = case.stat()
        self.stream = stream

    @classmethod
    def create(cls, case: Path) -> "OwnedRecord":
        if case.name != CASE or case != case.resolve(strict=True):
            raise StepError("Invalid registered system handoff case")
        path = case / NAME
        with path.open("xb") as creator:
            creator.write(b"ready\n")
            creator.flush()
            # Keep just a non-inheritable, read-only descriptor until fixture teardown.
            # No second lookup can turn a newer report with the same name into evidence.
            fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            stream = os.fdopen(fd, "rb")
            try:
                if not os.path.samestat(os.fstat(creator.fileno()), os.fstat(fd)):
                    raise StepError("The receiving-process record changed during setup")
                return cls(case, stream)
            except BaseException:
                stream.close()
                raise

    def read(self, step_case) -> bytes:
        invalid = "Missing or invalid isolated Linux receiving-process record"
        try:
            # CI passes the CLI's run directory relative to the checkout. Anchor it
            # without resolving aliases, and require this *same* setup and directory.
            if (self.stream.closed or Path(step_case).absolute() != self.case
                    or self.case.resolve(strict=True) != self.case
                    or not os.path.samestat(self.case.stat(), self.directory)):
                raise StepError(invalid)
            actual = os.fstat(self.stream.fileno())
            entry = (self.case / NAME).lstat()
            if (not stat.S_ISREG(entry.st_mode) or not os.path.samestat(actual, entry)
                    or actual.st_nlink != 1 or actual.st_size > 128):
                raise StepError(invalid)
            data = os.pread(self.stream.fileno(), 129, 0)
            if len(data) > 128:
                raise StepError(invalid)
            return data
        except StepError:
            raise
        except (OSError, RuntimeError, ValueError) as exc:
            raise StepError(invalid) from exc

    def close(self):
        self.stream.close()
