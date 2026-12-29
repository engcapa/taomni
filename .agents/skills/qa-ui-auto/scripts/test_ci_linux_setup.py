"""Exercise the real shell package helpers without touching the host's apt state."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("ci_linux_apt.sh")


@unittest.skipUnless(shutil.which("bash"), "Linux provisioning uses bash")
class LinuxPackageSetupTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.log = self.root / "commands.jsonl"
        self.apt = self.root / "apt"
        self.apt.mkdir()
        self.bin = self.root / "bin"
        self.bin.mkdir()
        sudo = self.bin / "sudo"
        sudo.write_text("""#!/usr/bin/env python3
import json, os, subprocess, sys
with open(os.environ['QA_APT_COMMAND_LOG'], 'a') as log:
    log.write(json.dumps(sys.argv[1:]) + '\\n')
if sys.argv[1] == 'tee':
    raise SystemExit(subprocess.run(sys.argv[1:]).returncode)
raise SystemExit(int(os.environ.get('QA_APT_EXIT_CODE', '0')))
""")
        sudo.chmod(0o755)
        self.env = {**os.environ, "PATH": f"{self.bin}{os.pathsep}{os.environ['PATH']}",
                    "QA_APT_COMMAND_LOG": str(self.log), "GITHUB_ACTIONS": "true"}

    def shell(self, action, *args):
        return subprocess.run(["bash", "-euc", 'source "$1"; "$2" "${@:3}"',
                               "qa-apt-test", str(SCRIPT), action, *args],
                              env=self.env, capture_output=True, text=True)

    def commands(self):
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def test_package_install_preserves_explicit_packages_and_bounds_network_stalls(self):
        result = self.shell("install_packages", "lxqt-core", "fcitx5-frontend-gtk3")
        self.assertEqual(result.returncode, 0, result.stderr)
        command, = self.commands()
        self.assertEqual(command[-2:], ["lxqt-core", "fcitx5-frontend-gtk3"])
        self.assertIn("--no-install-recommends", command)
        self.assertIn("DEBIAN_FRONTEND=noninteractive", command)
        for option in ("Acquire::Retries=3", "Acquire::http::Timeout=15", "Acquire::https::Timeout=15"):
            self.assertIn(option, command)

    def test_package_failure_is_not_swallowed(self):
        self.env["QA_APT_EXIT_CODE"] = "100"
        self.assertEqual(self.shell("install_packages", "missing-package").returncode, 100)
        self.assertEqual(self.shell("update_package_index").returncode, 100)

    def test_hosted_ubuntu_profiles_use_official_https_mirrors(self):
        archive = self.apt / "apt-mirrors.txt"
        security = self.apt / "apt-mirrors-security.txt"
        for profile in ("ubuntu-22.04-x11", "ubuntu-22.04-vnc", "ubuntu-24.04", "ubuntu-24.04-xvfb",
                        "ubuntu-26.04-wayland"):
            with self.subTest(profile=profile):
                archive.write_text("http://azure.archive.ubuntu.com/ubuntu/\n")
                security.write_text("http://azure.archive.ubuntu.com/ubuntu/\n")
                result = self.shell("prepare_apt_mirrors", profile, str(self.apt))
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(archive.read_text(), "https://archive.ubuntu.com/ubuntu/\n")
                self.assertEqual(security.read_text(), "https://security.ubuntu.com/ubuntu/\n")

    def browser_steps(self):
        import yaml
        action = SCRIPT.parents[4] / ".github/actions/qa-runtime/action.yml"
        return yaml.safe_load(action.read_text())["runs"]["steps"]

    def test_browser_install_prepares_hosted_ubuntu_mirrors_before_both_cache_paths(self):
        steps = self.browser_steps()
        prepare = next(s for s in steps if s.get("name") == "Prepare Ubuntu browser package mirrors")
        install = next(s for s in steps if s.get("name") == "Install Playwright Chromium")
        self.assertLess(steps.index(prepare), steps.index(install))
        self.assertEqual(prepare["if"], "inputs.mode == 'browser' && runner.os == 'Linux' && "
                         "runner.environment == 'github-hosted'")
        self.assertIn("source /etc/os-release", prepare["run"])
        self.assertIn("source .agents/skills/qa-ui-auto/scripts/ci_linux_apt.sh", prepare["run"])
        self.assertIn('prepare_apt_mirrors "$ID-${VERSION_ID:-}"', prepare["run"])
        self.assertNotIn("continue-on-error", prepare)
        self.assertNotIn("continue-on-error", install)

    def browser_install(self, system, hit, failures):
        install = next(s for s in self.browser_steps() if s.get("name") == "Install Playwright Chromium")
        script = install["run"].replace("${{ steps.playwright-cache.outputs.cache-hit }}", hit)
        # Run only the shell control flow. The interpreter and delay are fakes.
        stub = r"""
attempts=0
python() {
  echo "$*" >> "$QA_APT_COMMAND_LOG"
  attempts=$((attempts+1))
  if (( attempts <= FAILURES )); then return 42; fi
}
sleep() { :; }
"""
        self.log.write_text("")
        env = dict(self.env, RUNNER_OS=system, FAILURES=str(failures))
        result = subprocess.run(["bash", "-euc", stub + script], env=env, text=True, capture_output=True)
        return result.returncode, self.log.read_text().splitlines()

    def test_cached_browser_still_installs_linux_packages_and_retries_without_skipping(self):
        command = "-m playwright install-deps chromium"
        self.assertEqual(self.browser_install("Linux", "true", 0), (0, [command]))
        self.assertEqual(self.browser_install("Linux", "true", 1), (0, [command] * 2))
        self.assertEqual(self.browser_install("Linux", "true", 3), (42, [command] * 3))
        for system in ("Windows", "macOS"):
            self.assertEqual(self.browser_install(system, "true", 0), (0, []))

    def test_browser_miss_preserves_chromium_and_dependencies_and_final_error(self):
        command = "-m playwright install --with-deps chromium"
        for system in ("Linux", "Windows", "macOS"):
            self.assertEqual(self.browser_install(system, "false", 0), (0, [command]))
            self.assertEqual(self.browser_install(system, "", 2), (0, [command] * 3))
            self.assertEqual(self.browser_install(system, "false", 3), (42, [command] * 3))

    def test_other_profiles_and_local_machines_keep_their_mirrors(self):
        archive = self.apt / "apt-mirrors.txt"
        for profile, hosted in (("debian-13", "true"), ("ubuntu-26.04-wayland", "false"),
                                ("ubuntu-22.04-x11", "false")):
            with self.subTest(profile=profile, hosted=hosted):
                self.env["GITHUB_ACTIONS"] = hosted
                archive.write_text("original mirror\n")
                result = self.shell("prepare_apt_mirrors", profile, str(self.apt))
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(archive.read_text(), "original mirror\n")
        self.assertFalse(self.log.exists())

    def test_absent_mirror_lists_are_not_created(self):
        result = self.shell("prepare_apt_mirrors", "ubuntu-22.04-x11", str(self.apt))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(list(self.apt.iterdir()), [])

    def test_wayland_browser_platform_persists_for_later_mobile_steps(self):
        github_env = self.root / "github-env"
        self.env["GITHUB_ENV"] = str(github_env)
        self.env.pop("PLAYWRIGHT_HOST_PLATFORM_OVERRIDE", None)
        command = ('source "$1"; configure_playwright_platform "$2"; '
                   'printf "%s" "${PLAYWRIGHT_HOST_PLATFORM_OVERRIDE:-}"')
        for profile in ("ubuntu-24.04-xvfb", "ubuntu-22.04-x11"):
            result = subprocess.run(["bash", "-euc", command, "qa-playwright-test",
                                     str(SCRIPT), profile], env=self.env,
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, "")
            self.assertFalse(github_env.exists())
        result = subprocess.run(["bash", "-euc", command, "qa-playwright-test",
                                 str(SCRIPT), "ubuntu-26.04-wayland"], env=self.env,
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "ubuntu24.04-x64")
        self.assertEqual(github_env.read_text(),
                         "PLAYWRIGHT_HOST_PLATFORM_OVERRIDE=ubuntu24.04-x64\n")
        self.assertFalse(self.log.exists())

    def test_setup_skips_runtime_packages_and_installs_lld_on_build(self):
        setup_script = Path(__file__).with_name("ci_linux_setup.sh")
        cases = {}
        for operation in ("build", "run"):
            self.log.unlink(missing_ok=True)
            env = {
                **self.env,
                "GITHUB_ACTIONS": "false",
                "QA_OPERATION": operation,
                "QA_LINUX_PROFILE": "ubuntu-24.04-xvfb",
                "QA_CAPABILITIES": "",
            }
            result = subprocess.run(["bash", str(setup_script)], env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            installed = []
            for cmd in self.commands():
                if "install" in cmd:
                    installed.extend(cmd[cmd.index("--no-install-recommends") + 1:])
            cases[operation] = set(installed)
        self.assertIn("libwebkit2gtk-4.1-dev", cases["build"])
        self.assertIn("lld", cases["build"])
        for runtime_only in ("fonts-noto-cjk", "gstreamer1.0-libav", "tesseract-ocr", "webkit2gtk-driver", "dbus-x11",
                             "gir1.2-webkit2-4.1", "gir1.2-atspi-2.0"):
            self.assertNotIn(runtime_only, cases["build"])
            self.assertIn(runtime_only, cases["run"])
        self.assertNotIn("lld", cases["run"])


if __name__ == "__main__":
    unittest.main()
