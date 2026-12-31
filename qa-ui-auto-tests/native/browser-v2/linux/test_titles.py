"""PID title spelling and redaction controls for the offline CEF process census."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from control_clock import Clock
from control_history import History
import sandbox_observer as observer

CLIENT = observer.CLIENT.encode()
OPTIONS = [b"--type=utility", b"--utility-sub-type=network.mojom.NetworkService",
           b"--service-sandbox-type=network", b"--opaque=/private/must-not-escape"]


class Titles(unittest.TestCase):
    def test_packed_and_nul_separated_spelling_retain_the_same_process_hints(self):
        for sep, form in ((b"\0", "argv"), (b" ", "title")):
            raw = sep.join([CLIENT, *OPTIONS]) + b"\0" * 37
            with self.subTest(form=form):
                for image in (observer.CLIENT, None):
                    fields = observer.describe_arguments(raw, image)
                    self.assertEqual(fields["argumentFormat"], form)
                    self.assertEqual(fields["argumentCount"], 5)
                    self.assertEqual(fields["role"], "network")
                    self.assertEqual(fields["serviceSandbox"], "network")
                    self.assertNotIn("must-not-escape", str(fields))
                    self.assertFalse(fields["unsafeOption"])
                self.assertEqual(observer.describe_arguments(raw, observer.HOST)["role"], "unknown")

    def test_only_the_exact_owner_program_without_flags_can_claim_browser(self):
        self.assertEqual(observer.describe_arguments(CLIENT + b"\0")["role"], "browser")
        self.assertEqual(observer.describe_arguments(observer.HOST.encode())["role"], "supervisor")
        for raw in (CLIENT + b" --type=", CLIENT + b"\0--type", CLIENT + b" --argument",
                    CLIENT + b" --type=renderer --type=renderer", CLIENT + b" --type=renderer --type",
                    b"/unrecognized/path --type=renderer", b"/other --type=utility",
                    CLIENT + b"\0--type=utility\0--utility-sub-type=not-registered",
                    CLIENT + b" --type=utility --utility-sub-type=network.mojom.NetworkService"
                             b" --utility-sub-type=other"):
            with self.subTest(raw=raw):
                self.assertEqual(observer.describe_arguments(raw, observer.CLIENT)["role"], "unknown")

    def test_conflicting_role_and_sandbox_switches_are_never_role_evidence(self):
        for args in (b"--type=zygote -type=renderer", b"--type=renderer --service-sandbox-type=none",
                     b"--type=gpu-process --utility-sub-type=network.mojom.NetworkService",
                     b"--type=utility --utility-sub-type=network.mojom.NetworkService"
                     b" --service-sandbox-type=network -service-sandbox-type=none",
                     b"--type=zygote -- --type=renderer", b"-- --type=zygote"):
            for separator in (b" ", b"\0"):
                with self.subTest(args=args, separator=separator):
                    raw = separator.join([CLIENT, *args.split()])
                    self.assertEqual(observer.describe_arguments(raw, observer.CLIENT)["role"], "unknown")

    def test_offline_resolver_is_one_argument_in_both_kernel_forms(self):
        rule = b"--host-resolver-rules=MAP * ~NOTFOUND"
        for sep in (b" ", b"\0"):
            raw = sep.join([CLIENT, *OPTIONS, rule])
            row = observer.describe_arguments(raw, observer.CLIENT)
            self.assertEqual(row["argumentCount"], 6)
            self.assertEqual(row["role"], "network")
            self.assertNotIn("NOTFOUND", str(row))
            for bad in (rule + b" extra", rule.replace(b"*", b"example"), rule + sep + rule):
                with self.assertRaises(ValueError):
                    observer.describe_arguments(sep.join([CLIENT, *OPTIONS, bad]), observer.CLIENT)

    def test_mixed_malformed_or_oversized_titles_fail_closed(self):
        for raw in (b"", b"\0", b"\xFF", CLIENT + b" --type=zygote\0--debug",
                    CLIENT + b"\0\0--type=renderer", CLIENT + b"\n--type=renderer",
                    CLIENT + b" --type=renderer\0--type=utility\0", b'a' * 131073):
            with self.subTest(size=len(raw)), self.assertRaises(ValueError):
                observer.describe_arguments(raw)
        with tempfile.TemporaryDirectory() as work:
            (Path(work) / "cmdline").write_bytes(CLIENT + b"\0" * 131072)
            with self.assertRaises(ValueError):
                observer.read_arguments(Path(work))

    def test_unsafe_switch_names_exclude_values_and_do_not_decay(self):
        for sep in (b"\0", b" "):
            raw = sep.join([CLIENT, b"--type=zygote", b"--no-zygote-sandbox",
                            b"--remote-debugging-port=8888", b"--profile=redact-this"])
            fields = observer.describe_arguments(raw)
            self.assertEqual(fields["role"], "zygote")
            self.assertTrue(fields["unsafeOption"])
            self.assertEqual(fields["unsafeSwitches"], ["--no-zygote-sandbox", "--remote-debugging"])
            self.assertNotIn("8888", str(fields))
            self.assertNotIn("redact-this", str(fields))
            row = (101, 3, "S")
            history = History(Clock({}))
            with patch("control_history.child_usage", return_value={
                    "minorFaults": 0, "majorFaults": 0, "userTicks": 0, "systemTicks": 0}), patch(
                    "control_history.read_arguments", side_effect=[
                        fields, observer.describe_arguments(CLIENT + b" --type=renderer")]):
                history.sample({10: row})
                history.sample({10: row})
            result = history.receipt()
            self.assertIn("unsafe-option", result["blockers"])
            self.assertEqual(result["processes"][0]["unsafeSwitches"], fields["unsafeSwitches"])
            self.assertNotIn("redact-this", str(result))
