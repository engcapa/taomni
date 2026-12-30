"""Process labels alone can never prove isolation for the Linux control."""

import unittest

import sandbox_observer as observer


class ProcessLabels(unittest.TestCase):
    def test_conflicting_gpu_flags_and_fallbacks_are_sticky_refusals(self):
        for separator in (b" ", b"\0"):
            for arg in (
                b"--no-zygote",
                b"--no-zygote-sandbox",
                b"--no-unsandboxed-zygote=no",
                b"--gpu-sandbox-failures-fatal=no",
                b"--gpu-sandbox-failures-fatal=secret",
                b"--gpu-sandbox-start-early=no",
                b"--in-process-gpu",
                b"--disable-gpu-sandbox",
                b"--disable-gpu",
                b"--gpu-launcher=secret",
                b"--utility-cmd-prefix=secret",
                b"--renderer-cmd-prefix=secret",
                b"--zygote-cmd-prefix=secret",
            ):
                with self.subTest(separator=separator, arg=arg):
                    raw = separator.join((observer.CLIENT.encode(), b"--type=gpu-process", arg))
                    result = observer.describe_arguments(raw, observer.CLIENT)
                    self.assertTrue(result["unsafeOption"])
                    self.assertEqual(result["unsafeSwitches"], [arg.decode().split("=")[0]])
                    self.assertNotIn("secret", repr(result))

    def test_gpu_request_does_not_identify_a_service_or_make_a_filter(self):
        raw = b"\0".join((observer.CLIENT.encode(), b"--type=gpu-process",
                          b"--gpu-sandbox-failures-fatal=yes", b"--gpu-sandbox-start-early"))
        result = observer.describe_arguments(raw, observer.CLIENT)
        self.assertFalse(result["unsafeOption"])
        self.assertEqual(result["serviceSandbox"], "")
        self.assertNotIn("filters", result)

    def test_ambiguous_gpu_policy_is_refused(self):
        for switch in ("--gpu-sandbox-failures-fatal=yes", "--gpu-sandbox-start-early"):
            self.assertEqual(observer.unsafe_switches([switch, switch]), [switch.split("=")[0]])
        self.assertEqual(observer.unsafe_switches(["--disable-gpu-memory-buffer-video-frames"]), [])

    def test_broker_titles_are_diagnostic_only(self):
        for separator in (b" ", b"\0"):
            for label in ("broker", "utility-broker", "gpu-process-broker", "my-secret-broker"):
                with self.subTest(separator=separator, label=label):
                    raw = separator.join((observer.CLIENT.encode(), ("--type=" + label).encode()))
                    result = observer.describe_arguments(raw, observer.CLIENT)
                    self.assertEqual(result["role"], "unknown")
                    self.assertEqual(result["serviceSandbox"], "")
                    self.assertEqual(result["brokerHint"], "" if "secret" in label else label)
                    self.assertNotIn("secret", repr(result))
                    self.assertEqual(observer.describe_arguments(raw, observer.HOST)["brokerHint"], "")
                    self.assertEqual(observer.describe_arguments(raw + separator + b"--other", observer.CLIENT)["brokerHint"], "")


if __name__ == "__main__":
    unittest.main()
