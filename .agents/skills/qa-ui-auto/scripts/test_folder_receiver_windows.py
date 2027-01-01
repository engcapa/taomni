"""Opt-in real Win32 contracts; run serially with other Native sessions."""
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest

from qa_ui_auto.console_process import console_kwargs


@unittest.skipUnless(platform.system() == "Windows" and os.environ.get("QA_WINDOWS_DIALOG_E2E") == "1",
                     "Real Win32 receiver contracts require the explicit serial Native opt-in")
class NativeReceiverContracts(unittest.TestCase):
    def test_real_transient_native_state_preserves_ownership_and_a_bounded_failure(self):
        root = Path(__file__).parent
        helper = Path(os.environ.get("QA_WINDOWS_RECEIVER_SOURCE", root / "qa_ui_auto/folder_dialog_windows.ps1"))
        harness = root / "windows_receiver_contracts.cs"
        script = r"""
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$source = [IO.File]::ReadAllText($env:QA_RECEIVER_HELPER)
$native = [regex]::Match($source, '(?s)Add-Type @"\r?\n(.*?)\r?\n"@').Groups[1].Value
if (-not $native) {throw 'The native helper source was not found'}
Add-Type -TypeDefinition $native
Add-Type -Path $env:QA_RECEIVER_CONTRACTS
[QaReceiverContracts]::Run([QaFolderDialog]) | ConvertTo-Json -Depth 5 -Compress
"""
        with TemporaryDirectory() as directory:
            path = Path(directory) / "receiver-contracts.ps1"
            path.write_text(script, encoding="utf-8-sig")
            result = subprocess.run([shutil.which("pwsh") or "powershell", "-NoProfile", "-File", str(path)],
                env={**os.environ, "QA_RECEIVER_HELPER": str(helper), "QA_RECEIVER_CONTRACTS": str(harness)},
                capture_output=True, encoding="utf-8", timeout=40, **console_kwargs())
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = json.loads(result.stdout)
        self.assertEqual({row["check"] for row in rows}, {
            "transient-disabled", "wrong-parent", "wrong-process", "permanent-disabled"})
        self.assertTrue(all(row["passed"] for row in rows))
        print(json.dumps(rows), flush=True)


if __name__ == "__main__":
    unittest.main()
