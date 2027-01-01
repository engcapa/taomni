"""Launch a Windows QA app with raw positional file arguments via tauri-driver.

MSEdgeDriver parses every entry in ``ms:edgeOptions.args`` as a Chromium switch:
it prefixes bare paths with ``--``, lowercases them, and drops entries whose
names contain whitespace (such as ``打开 100% #1.txt``). Passing a single
``--qa-open-files-manifest=<path>`` switch preserves the value verbatim, and a
tiny run-owned launcher forwards the original UTF-8 positional arguments to the
verified QA executable without modifying production CLI handling.
"""
from __future__ import annotations

import base64
from dataclasses import dataclass
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from qa_ui_auto.console_process import console_kwargs
from native_webdriver_transport import WebDriverError

MANIFEST_SWITCH = "--qa-open-files-manifest="

LAUNCHER_SOURCE = r"""
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

internal static class TaomniQaOpenFilesLauncher {
    private const string ManifestSwitch = "--qa-open-files-manifest=";
    private const int JobObjectExtendedLimitInformation = 9;
    private const uint JobObjectLimitKillOnJobClose = 0x2000;

    [StructLayout(LayoutKind.Sequential)]
    private struct IoCounters {
        public ulong ReadOperationCount, WriteOperationCount, OtherOperationCount;
        public ulong ReadTransferCount, WriteTransferCount, OtherTransferCount;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct BasicLimitInformation {
        public long PerProcessUserTimeLimit, PerJobUserTimeLimit;
        public uint LimitFlags;
        public UIntPtr MinimumWorkingSetSize, MaximumWorkingSetSize;
        public uint ActiveProcessLimit;
        public UIntPtr Affinity;
        public uint PriorityClass, SchedulingClass;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ExtendedLimitInformation {
        public BasicLimitInformation BasicLimitInformation;
        public IoCounters IoInfo;
        public UIntPtr ProcessMemoryLimit, JobMemoryLimit;
        public UIntPtr PeakProcessMemoryUsed, PeakJobMemoryUsed;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr CreateJobObject(IntPtr attributes, string name);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetInformationJobObject(
        IntPtr job, int infoClass, ref ExtendedLimitInformation info, int length);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);

    private static string QuoteArg(string arg) {
        var builder = new StringBuilder(arg.Length + 2);
        builder.Append('"');
        int backslashes = 0;
        foreach (char ch in arg) {
            if (ch == '\\') {
                backslashes++;
            } else if (ch == '"') {
                builder.Append('\\', backslashes * 2 + 1);
                builder.Append('"');
                backslashes = 0;
            } else {
                builder.Append('\\', backslashes);
                builder.Append(ch);
                backslashes = 0;
            }
        }
        builder.Append('\\', backslashes * 2);
        builder.Append('"');
        return builder.ToString();
    }

    private static IntPtr AttachKillOnCloseJob(Process child) {
        IntPtr job = CreateJobObject(IntPtr.Zero, null);
        if (job == IntPtr.Zero) return IntPtr.Zero;
        var info = new ExtendedLimitInformation();
        info.BasicLimitInformation.LimitFlags = JobObjectLimitKillOnJobClose;
        if (!SetInformationJobObject(
                job, JobObjectExtendedLimitInformation, ref info, Marshal.SizeOf(info))
            || !AssignProcessToJobObject(job, child.Handle)) {
            CloseHandle(job);
            return IntPtr.Zero;
        }
        return job;
    }

    private static int Main(string[] args) {
        string manifestPath = null;
        foreach (string arg in args) {
            if (arg.StartsWith(ManifestSwitch, StringComparison.OrdinalIgnoreCase)) {
                manifestPath = arg.Substring(ManifestSwitch.Length);
                break;
            }
        }
        if (string.IsNullOrEmpty(manifestPath) || !File.Exists(manifestPath)) {
            Console.Error.WriteLine("Missing QA open-files manifest");
            return 2;
        }
        var items = new List<string>();
        foreach (string line in File.ReadAllLines(manifestPath, Encoding.ASCII)) {
            if (line.Length == 0) continue;
            items.Add(Encoding.UTF8.GetString(Convert.FromBase64String(line)));
        }
        if (items.Count < 2 || !File.Exists(items[0])) {
            Console.Error.WriteLine("Invalid QA open-files manifest");
            return 3;
        }
        var quoted = new string[items.Count - 1];
        for (int i = 1; i < items.Count; i++) {
            quoted[i - 1] = QuoteArg(items[i]);
        }
        var startInfo = new ProcessStartInfo {
            FileName = items[0],
            Arguments = string.Join(" ", quoted),
            WorkingDirectory = Environment.CurrentDirectory,
            UseShellExecute = false,
        };
        using (Process child = Process.Start(startInfo)) {
            if (child == null) return 4;
            IntPtr job = AttachKillOnCloseJob(child);
            try {
                child.WaitForExit();
                return child.ExitCode;
            } finally {
                if (job != IntPtr.Zero) CloseHandle(job);
            }
        }
    }
}
"""


def find_csc() -> Path:
    found = shutil.which("csc")
    if found:
        return Path(found)
    windir = Path(os.environ.get("WINDIR", r"C:\Windows"))
    for relative in (
        Path("Microsoft.NET/Framework64/v4.0.30319/csc.exe"),
        Path("Microsoft.NET/Framework/v4.0.30319/csc.exe"),
    ):
        candidate = windir / relative
        if candidate.is_file():
            return candidate
    raise WebDriverError(
        "Windows C# compiler (csc.exe) not found; cannot launch QA app with raw positional file arguments"
    )


def encode_manifest(application: Path, open_files: list[str]) -> str:
    entries = [str(application.resolve()), *open_files]
    return "\n".join(
        base64.b64encode(entry.encode("utf-8")).decode("ascii")
        for entry in entries
    ) + "\n"


@dataclass
class WindowsOpenFilesLauncher:
    directory: tempfile.TemporaryDirectory[str]
    executable: Path
    manifest: Path

    @property
    def switch_arg(self) -> str:
        return f"{MANIFEST_SWITCH}{self.manifest}"

    def cleanup(self) -> None:
        self.directory.cleanup()


def prepare_open_files_launcher(application: Path, open_files: list[str]) -> WindowsOpenFilesLauncher:
    """Compile a disposable Windows launcher forwarding exact UTF-8 file args."""
    compiler = find_csc()
    directory = tempfile.TemporaryDirectory(prefix="taomni-qa-open-files-")
    try:
        root = Path(directory.name)
        source = root / "launcher.cs"
        executable = root / "taomni-qa-open-files-launcher.exe"
        manifest = root / "manifest.b64"
        source.write_text(LAUNCHER_SOURCE, encoding="utf-8")
        manifest.write_text(encode_manifest(application, open_files), encoding="ascii")
        result = subprocess.run(
            [
                str(compiler),
                "/nologo",
                "/target:winexe",
                "/utf8output",
                "/optimize+",
                f"/out:{executable}",
                str(source),
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=60,
            **console_kwargs(),
        )
        if result.returncode != 0 or not executable.is_file():
            detail = (result.stderr or result.stdout).strip()
            raise WebDriverError(f"Failed to compile Windows open-files launcher: {detail}")
        return WindowsOpenFilesLauncher(directory=directory, executable=executable, manifest=manifest)
    except Exception:
        directory.cleanup()
        raise
