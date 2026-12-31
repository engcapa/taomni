"""Contract tests without installing packages, touching permissions or running ELF tools."""
import copy
from io import BytesIO
from pathlib import Path
import struct
import tarfile
import unittest

import verify_linux_companions as gate


def archive(*entries):
    stream = BytesIO()
    with tarfile.open(mode="w", fileobj=stream) as tar:
        for entry in entries:
            body = b"payload" if entry.isfile() else b""
            entry.size = len(body)
            tar.addfile(entry, BytesIO(body))
    stream.seek(0)
    return stream


def item(name, kind=tarfile.REGTYPE, mode=0o755):
    entry = tarfile.TarInfo(name)
    entry.type = kind
    entry.mode = mode
    if entry.islnk() or entry.issym():
        entry.linkname = "usr/bin/taomni"
    return entry


def read(*entries):
    received = {}
    listing = gate.read_members(
        archive(*entries),
        lambda leaf, entry, body: received.update({leaf: (entry.mode, body.read())}),
    )
    return listing, received


def elf(machine=62, kind=3):
    header = bytearray(b"\x7fELF\x02\x01\x01" + bytes(57))
    struct.pack_into("<HH", header, 16, kind, machine)
    return header


def glibc(*versions):
    return (
        "Version definition section '.gnu.version_d'\n"
        "Name: GLIBC_99.9 Flags: none\n"
        "Version needs section '.gnu.version_r'\n"
        + "".join(f"  0x0020:   Name: GLIBC_{version}  Flags: none  Version: 4\n" for version in versions)
    )


class CompanionArchive(unittest.TestCase):
    def setUp(self):
        self.core = item("./usr/bin/taomni")
        self.cli = item("usr/bin/taomni-cli")

    def test_only_known_leaf_names_are_delivered_but_the_whole_inventory_is_checked(self):
        listing, received = read(
            item(".", tarfile.DIRTYPE), item("./usr", tarfile.DIRTYPE),
            item("./usr/bin", tarfile.DIRTYPE), item("usr/lib/taomni", tarfile.DIRTYPE),
            self.cli, self.core, item("usr/bin/acp-fake-agent"),
        )
        self.assertIn("usr/bin/acp-fake-agent", listing)
        self.assertEqual(received, {name: (0o755, b"payload") for name in gate.NAMES})

    def test_missing_redirected_or_duplicate_program_is_rejected(self):
        for entries in (
            [self.core], [self.cli], [self.cli, self.core, item("./usr/bin/taomni-cli")],
            [self.cli, self.core, item("opt/taomni")],
            [item("./usr/bin", tarfile.SYMTYPE), self.core, self.cli],
            [self.core, self.cli, item("./usr", tarfile.REGTYPE)],
        ):
            with self.subTest(names=[e.name for e in entries]), self.assertRaises(ValueError):
                read(*entries)

    def test_unsafe_names_never_reach_the_installer_listing(self):
        for name in ("", "../bin", "/usr/bin", "usr//bin", "././usr", "dir/../bin", "x\ny", "x\x7f"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                gate.member_name(name)

    def test_links_devices_and_directories_are_not_companions(self):
        for kind in (tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.DIRTYPE, tarfile.FIFOTYPE, tarfile.CHRTYPE):
            with self.subTest(kind=kind), self.assertRaises(ValueError):
                read(self.core, item(self.cli.name, kind))

    def test_modes_must_match_the_installed_policy_before_copying(self):
        for mode in (0o644, 0o775, 0o777, 0o6755, 0o1755, 0o700):
            with self.subTest(mode=mode), self.assertRaises(ValueError):
                read(self.core, item(self.cli.name, mode=mode))
        for leaf, maximum in gate.MAX_FILE.items():
            gate.regular(leaf, maximum, 0o755)
            for size in (0, maximum + 1):
                with self.subTest(leaf=leaf, size=size), self.assertRaises(ValueError):
                    gate.regular(leaf, size, 0o755)

    def test_short_data_is_not_a_successful_extraction(self):
        stream = BytesIO(archive(self.core, self.cli).getvalue()[:1538])
        with self.assertRaises(tarfile.ReadError):
            gate.read_members(stream, lambda _name, _entry, body: body.read())


class LinuxBuild(unittest.TestCase):
    def setUp(self):
        self.staged = {
            name: dict(arch="x86_64", textSha256="text-" + name, rodataSha256="constants-" + name,
                       sha256="complete-" + name)
            for name in gate.NAMES
        }
        self.packages = {fmt: copy.deepcopy(self.staged) for fmt in gate.FORMATS}

    def verify(self):
        gate.verify_pair(self.packages, self.staged)

    def test_only_the_two_declared_elf_targets_are_supported(self):
        self.assertEqual(gate.architecture(elf()), "x86_64")
        self.assertEqual(gate.architecture(elf(183, 2)), "aarch64")
        for header in (elf(3), elf(kind=1), elf()[:63], bytes(64)):
            with self.assertRaises(ValueError):
                gate.architecture(header)

    def test_glibc_uses_needs_and_never_raises_the_supported_ceiling(self):
        self.assertEqual(gate.glibc_ceiling(glibc("2.9", "2.35", "2.2.5"), "2.35"), "2.35")
        for ceiling, requirements in (
            ("2.34", ("2.35",)), ("2.36", ("2.35",)), ("2.35", ("PRIVATE",)),
            ("2.35", ("2.36",)), ("2.35", ()), ("2x35", ("2.35",)),
        ):
            with self.subTest(ceiling=ceiling, needs=requirements), self.assertRaises(ValueError):
                gate.glibc_ceiling(glibc(*requirements), ceiling)

    def test_installed_package_binds_its_original_bytes(self):
        self.verify()
        for fmt in ("deb", "rpm"):
            for name in gate.NAMES:
                current = self.packages[fmt][name]
                current["sha256"] = "substitution"
                with self.subTest(fmt=fmt, name=name), self.assertRaises(ValueError):
                    self.verify()
                current.update(self.staged[name])

    def test_repacked_image_still_requires_both_sections_and_architecture(self):
        self.packages["appimage"]["taomni-cli"]["sha256"] = "repacked"
        self.verify()
        for name in gate.NAMES:
            for field in ("textSha256", "rodataSha256", "arch"):
                current = self.packages["appimage"][name]
                current[field] = "substitution"
                with self.subTest(name=name, field=field), self.assertRaises(ValueError):
                    self.verify()
                current.update(self.staged[name])

    def test_missing_pair_or_mixed_targets_cannot_form_a_receipt(self):
        for pair in (self.packages, *self.packages.values(), self.staged):
            key, value = pair.popitem()
            with self.assertRaises(ValueError):
                self.verify()
            pair[key] = value
        self.staged["taomni-cli"]["arch"] = "aarch64"
        for pair in self.packages.values():
            pair["taomni-cli"]["arch"] = "aarch64"
        with self.assertRaises(ValueError):
            self.verify()

    def test_release_gate_keeps_both_archives_and_the_runtime_receipt(self):
        scripts = Path(__file__).resolve().parent
        shell = (scripts / "verify-linux-release-bundle.sh").read_text(encoding="utf-8")
        packages = (scripts / "install-linux-release-deps.sh").read_text(encoding="utf-8").split()
        for needle in (
            "dpkg-deb --fsys-tarfile", "rpm2cpio", "bsdtar -cf - --format pax @-",
            "set -euo pipefail", "test_verify_linux_companions.py",
            "--appimage-extract", 'verify "$work"', "linux-appimage-runtime/agent-companion.json",
        ):
            self.assertIn(needle, shell)
        self.assertEqual(shell.count('extract "$work/'), 2)
        for package in ("rpm2cpio", "libarchive-tools", "binutils"):
            self.assertIn(package, packages)

    def test_release_test_uses_the_actual_packaging_version(self):
        manifest = {"version": "0.1.0"}
        self.assertEqual(gate.build_version(manifest, ""), "0.1.0")
        self.assertEqual(gate.build_version(manifest, '{"version":"0.2.0-qa.1"}'), "0.2.0-qa.1")
        with self.assertRaises(ValueError):
            gate.build_version(manifest, '{"version":"unknown"}')


if __name__ == "__main__":
    unittest.main()
