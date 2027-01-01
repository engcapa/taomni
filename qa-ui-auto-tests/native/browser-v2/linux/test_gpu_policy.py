"""Process labels alone can never prove isolation for the Linux control."""

import unittest

import sandbox_observer as observer


class ProcessLabels(unittest.TestCase):
    def test_inherited_display_argument_is_diagnostic_for_only_one_network_profile(self):
        args = ["--type=utility", "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=network", "--use-gl=disabled"]

        def read(argv):
            return observer.describe_arguments("\0".join([observer.CLIENT, *argv]).encode(), observer.CLIENT)

        result = read(args)
        self.assertTrue(result["displayNetworkCommand"])
        self.assertFalse(result["displayProbeCommand"])
        self.assertTrue(result["unsafeOption"])
        self.assertEqual(result["unsafeSwitches"], ["--use-gl"])
        for extra in (*args, "-service-sandbox-type=network", "--no-sandbox", "--disable-gpu",
                      "--gpu-sandbox-failures-fatal=yes", "--use-angle=swiftshader", "--gpu-sandbox-start-early"):
            with self.subTest(extra=extra):
                self.assertFalse(read([*args, extra])["displayNetworkCommand"])
        for i in range(len(args)):
            self.assertFalse(read(args[:i] + args[i+1:])["displayNetworkCommand"])

    def test_conflicting_gpu_flags_and_fallbacks_are_sticky_refusals(self):
        for separator in (b" ", b"\0"):
            for arg in (
                b"--allow-sandbox-debugging",
                b"--disable-landlock-sandbox",
                b"--gpu-sandbox-allow-sysv-shm",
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

    def test_offline_driver_is_never_a_webgl_fallback_or_permission_override(self):
        gpu = [observer.CLIENT, "--type=gpu-process", "--use-gl=angle", "--use-angle=swiftshader"]
        for separator in (" ", "\0"):
            def inspect(args):
                return observer.describe_arguments(separator.join(args).encode(), observer.CLIENT)
            self.assertTrue(inspect(gpu)["softwareDriverRequested"])
            self.assertFalse(inspect(gpu[:-1])["softwareDriverRequested"])
            for switch in (gpu[2], gpu[3], "--use-gl=disabled", "--use-angle=swiftshader-webgl",
                           "--enable-unsafe-swiftshader", "--enable-unsafe-webgpu=yes",
                           "--enable-features=WebGPUService<Study", "--ignore-gpu-blocklist",
                           "--disable-domain-blocking-for-3d-apis", "--use-webgpu-adapter=secret"):
                with self.subTest(option=switch):
                    result = inspect([*gpu, switch])
                    self.assertTrue(result["unsafeOption"])
                    self.assertFalse(result["softwareDriverRequested"])
                    self.assertNotIn("secret", repr(result))

    def test_display_probe_keeps_the_normal_driver_veto_and_requires_a_separate_gpu(self):
        import sandbox_observer as observer

        def describe(*options):
            return observer.describe_arguments("\x00".join((observer.CLIENT, *options)).encode(), observer.CLIENT)

        args = ["--type=gpu-process", "--gpu-sandbox-failures-fatal=yes", "--use-gl=disabled"]
        result = describe(*args)
        self.assertTrue(result["displayProbeCommand"])
        self.assertFalse(result["softwareDriverRequested"])
        self.assertTrue(result["unsafeOption"])
        self.assertEqual(result["unsafeSwitches"], ["--use-gl"])
        self.assertFalse(describe(*args[1:])["displayProbeCommand"])
        self.assertFalse(describe(args[0], args[2])["displayProbeCommand"])
        for extra in (*args, "--use-angle=swiftshader", "--gpu-sandbox-start-early",
                      "--disable-gpu", "--disable-gpu-sandbox", "--no-sandbox",
                      "--single-process", "--in-process-gpu", "-use-gl=disabled"):
            with self.subTest(extra=extra):
                self.assertFalse(describe(*args, extra)["displayProbeCommand"])

    def test_gpu_driver_intent_and_images_are_both_required_before_and_after_release(self):
        from control import admit
        from control_review import review
        from test_control_admission import pending
        from test_control_review import complete

        for host in (False, True):
            for index in range(3):
                for edit in ("missing", "altered", "intent", "alias"):
                    live, past = pending(host), complete(host)
                    for result in (live, past):
                        rows = result["samples"][index]["roles"]
                        gpu = next(item for item in rows if item["role"] == "gpu-process")
                        if edit == "missing":
                            gpu["runtimeImages"].remove("libvk_swiftshader.so")
                        elif edit == "altered":
                            gpu["runtimeImages"][2] = "libvulkan.so"
                        elif edit == "intent":
                            gpu["softwareDriverRequested"] = False
                        else:
                            gpu["softwareDriverRequested"] = 1
                    with self.subTest(host=host, index=index, edit=edit):
                        self.assertFalse(admit(live))
                        self.assertIn("gpu-process:driver-unverified", review(past))

    def test_gpu_fatal_must_be_explicit_and_unique(self):
        gpu = [observer.CLIENT, "--type=gpu-process"]
        fatal = "--gpu-sandbox-failures-fatal=yes"
        for separator in (b" ", b"\0"):
            def describe(*flags):
                raw = separator.join(s.encode() for s in gpu + list(flags))
                return observer.describe_arguments(raw, observer.CLIENT)
            self.assertTrue(describe(fatal)["gpuFailureFatal"])
            self.assertFalse(describe()["gpuFailureFatal"])
            for flag in (fatal, fatal[1:], "-allow-sandbox-debugging", "--gpu-sandbox-allow-sysv-shm",
                         "-disable-landlock-sandbox", "--gpu-sandbox-failures-fatal=secret"):
                self.assertFalse(describe(fatal, flag)["gpuFailureFatal"])
                self.assertTrue(describe(fatal, flag)["unsafeOption"])
                self.assertNotIn("secret", repr(describe(fatal, flag)))

    def test_each_observed_gpu_must_retain_the_fatal_option(self):
        from control import admit
        from control_review import review
        from test_control_admission import pending
        from test_control_review import complete

        for host in (True, False):
            for index in range(3):
                for value in (None, False, 1):
                    live, past = pending(host), complete(host)
                    for result in (live, past):
                        rows = result["samples"][index]["roles"]
                        gpu = next(item for item in rows if item["role"] == "gpu-process")
                        if value is None:
                            del gpu["gpuFailureFatal"]
                        else:
                            gpu["gpuFailureFatal"] = value
                    self.assertFalse(admit(live))
                    self.assertIn("gpu-process:fatal-unverified", review(past))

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
