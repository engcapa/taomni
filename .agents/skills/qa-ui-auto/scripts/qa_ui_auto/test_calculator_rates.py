"""Pure precondition checks. Only the trusted native case touches a QA cache."""
from pathlib import Path
import stat
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import Mock, patch

from .fixtures import calculator_rates as fixture
from .steps import StepError


class CalculatorRateFixtureTest(TestCase):
    def test_current_release_and_product_key_are_required_before_touching_any_cache(self):
        proof = dict(id="taomni-plugin-calculator", slug="calculator", version="0.1.2",
                     trust="plugins.updater.pubkey")
        fixture.check_package(proof)
        for change in [{"id": "other"}, {"slug": "calculator-alt"}, {"trust": "qa"},
                       {"version": "0.1.1"}, {"version": "0.1.3"}, {"version": "0.1.2+dev"}]:
            with self.subTest(change=change), self.assertRaises(StepError):
                fixture.check_package({**proof, **change})
        for invalid in [None, [], {}]:
            with self.subTest(invalid=invalid), self.assertRaises(StepError):
                fixture.check_package(invalid)

    def test_only_the_fixed_case_with_reset_and_signed_fixture_can_proceed(self):
        for name, fixtures in [
                ("other", ["reset_db", "calculator_signed", "calculator_rates_file"]),
                (fixture.CASE, ["reset_db", "calculator_rates_file"]),
                (fixture.CASE, ["calculator_signed", "calculator_rates_file"])]:
            owner = SimpleNamespace(case_id=name, fixtures=fixtures,
                                    values={"calculator_archive": "a", "calculator_signature": "s"})
            with self.assertRaises(StepError):
                fixture.setup(owner)

    def test_foreign_caller_or_parameters_cannot_choose_a_directory_payload_or_phase(self):
        with self.assertRaises(StepError):
            fixture.probe(SimpleNamespace(), {"phase": "seed"})
        sample = fixture.Sample(Path("unused"), (1, 2))
        owner = SimpleNamespace(calculator_rates_file=sample, case_dir=Path("case"))
        ctx = SimpleNamespace(fixture_context=owner, case_dir=owner.case_dir)
        for args in [{"phase": "seed", "path": "other"}, {"payload": "123"}, {"phase": "write"}, "remove"]:
            with self.assertRaises(StepError):
                fixture.probe(ctx, args)

    def test_existing_entries_are_rejected_including_zero_length_files(self):
        for size in [0, 1, 4096]:
            path = Mock()
            path.lstat.return_value = SimpleNamespace(st_size=size)
            with self.assertRaises(StepError):
                fixture.absent(path)

    def test_symlinks_reparse_points_extra_links_and_absent_identity_are_rejected(self):
        for mode, flags, links, inode in [
                (stat.S_IFLNK, 0, 1, 2), (stat.S_IFREG, 0x400, 1, 3),
                (stat.S_IFREG, 0, 2, 4), (stat.S_IFREG, 0, 1, 0), (stat.S_IFDIR, 0, 1, 5)]:
            path = Mock()
            path.resolve.return_value = path
            path.lstat.return_value = SimpleNamespace(st_mode=mode, st_file_attributes=flags, st_dev=1,
                                                     st_nlink=links, st_ino=inode)
            with self.subTest(mode=mode, flags=flags, links=links, inode=inode), self.assertRaises(StepError):
                fixture.observe(path, False)

    def test_unidentified_directories_and_files_never_pass_the_initial_observation(self):
        for directory, mode in [(True, stat.S_IFDIR), (False, stat.S_IFREG)]:
            for partial in [{"st_dev": 1}, {"st_ino": 2}, {"st_ino": 0, "st_dev": 0}]:
                path = Mock()
                path.resolve.return_value = path
                path.lstat.return_value = SimpleNamespace(st_mode=mode, st_nlink=1, **partial)
                with self.subTest(directory=directory, partial=partial), self.assertRaises(StepError):
                    fixture.observe(path, directory)
            path.lstat.return_value = SimpleNamespace(st_mode=mode, st_dev=0, st_ino=2, st_nlink=1)
            self.assertEqual(fixture.identity(fixture.observe(path, directory)), (0, 2))

    def test_a_changed_or_detached_file_cannot_be_removed(self):
        sample = fixture.Sample(Path("unused"), (1, 2), seeded=True, descriptor=99, created=((1, 2), 10))
        present = SimpleNamespace(st_dev=1, st_ino=3, st_mtime_ns=10, st_size=len(fixture.SAMPLE))
        with patch.object(sample, "profile"), patch.object(sample, "parents"), \
                patch.object(fixture, "observe", return_value=present), \
                patch.object(fixture.os, "fstat"), patch.object(fixture.os, "unlink") as unlink:
            with self.assertRaises(StepError):
                sample.clear(None)
            unlink.assert_not_called()

    def test_non_matching_contents_are_preserved(self):
        sample = fixture.Sample(Path("unused"), (1, 2), seeded=True, descriptor=99, created=((1, 2), 10))
        present = SimpleNamespace(st_dev=1, st_ino=2, st_mtime_ns=10, st_size=len(fixture.SAMPLE), st_nlink=1)
        with patch.object(sample, "profile"), patch.object(sample, "parents"), \
                patch.object(fixture, "observe", return_value=present), \
                patch.object(fixture.os, "fstat", return_value=present), \
                patch.object(fixture.os, "lseek"), patch.object(fixture.os, "read", return_value=b"changed"), \
                patch.object(fixture.os, "unlink") as unlink:
            with self.assertRaises(StepError):
                sample.clear(None)
            unlink.assert_not_called()
