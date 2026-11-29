$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Console]::OutputEncoding
Add-Type @"
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Runtime.InteropServices;
using System.Text;
public static class QaFolderDialog {
    public delegate bool Enumerate(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Enumerate callback, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr owner, Enumerate callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int count);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int count);
    [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr child);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr ReadTextMessage(IntPtr window, uint message, UIntPtr capacity, StringBuilder text,
                                        uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr SendControlMessage(IntPtr window, uint message, UIntPtr wParam, IntPtr lParam,
                                            uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
    public static string Text(IntPtr window) {
        var value = new StringBuilder(32768); GetWindowText(window, value, value.Capacity); return value.ToString();
    }
    public static string Class(IntPtr window) {
        var value = new StringBuilder(256); GetClassName(window, value, value.Capacity); return value.ToString();
    }
    private static int ProcessId(IntPtr window) { uint pid; GetWindowThreadProcessId(window, out pid); return (int)pid; }
    public static IntPtr[] Windows(IntPtr owner) {
        var found = new List<IntPtr>();
        Enumerate collect = (window, data) => { found.Add(window); return true; };
        if (owner == IntPtr.Zero) EnumWindows(collect, IntPtr.Zero); else EnumChildWindows(owner, collect, IntPtr.Zero);
        return found.ToArray();
    }
    private static IntPtr FindOwnedDialog(string application, string title) {
        var deadline = DateTime.UtcNow.AddSeconds(20);
        do {
            var owned = new List<IntPtr>();
            foreach (var window in Windows(IntPtr.Zero)) {
                if (!IsWindowVisible(window) || Class(window) != "#32770" || Text(window) != title) continue;
                try {
                    using (var process = Process.GetProcessById(ProcessId(window))) {
                        if (String.Equals(Path.GetFullPath(process.MainModule.FileName), application, StringComparison.OrdinalIgnoreCase)) {
                            owned.Add(window);
                        }
                    }
                } catch (System.ComponentModel.Win32Exception) { }
                  catch (ArgumentException) { }
                  catch (InvalidOperationException) { }
            }
            if (owned.Count == 1) return owned[0];
            Thread.Sleep(100);
        } while (DateTime.UtcNow < deadline);
        throw new InvalidOperationException("No unique Common Item Dialog owned by the QA executable");
    }

    private static IntPtr Control(IntPtr dialog, int id, string type) {
        var found = new List<IntPtr>();
        var details = new StringBuilder();
        foreach (var window in Windows(dialog)) {
            var controlId = GetDlgCtrlID(window);
            var controlClass = Class(window);
            if (controlId == id && controlClass == type && IsWindowVisible(window)) found.Add(window);
            details.AppendFormat("id={0},class={1},text={2}; ", controlId, controlClass, Text(window));
        }
        if (found.Count != 1) throw new InvalidOperationException("Chooser control " + id + "/" + type + " is not unique: " + details);
        return found[0];
    }

    private static bool HasAncestorClass(IntPtr window, IntPtr root, string className) {
        var current = GetParent(window);
        while (current != IntPtr.Zero && current != root) {
            if (Class(current) == className) return true;
            current = GetParent(current);
        }
        return false;
    }

    private static bool HasAncestorControlId(IntPtr window, IntPtr root, int id) {
        var current = GetParent(window);
        while (current != IntPtr.Zero && current != root) {
            if (GetDlgCtrlID(current) == id) return true;
            current = GetParent(current);
        }
        return false;
    }

    private static IntPtr FilenameControl(IntPtr dialog) {
        // Common Item Dialogs use Edit id1152 (folder picker), ComboBoxEx32
        // id1148 (Open/Save), or DUIViewWndClassName/FloatNotifySink ->
        // ComboBox -> Edit (Windows 10/11/Server 2025 Save As). Exclude the
        // address bar and search box (ReBarWindow32 / UniversalSearchBand /
        // SearchEditBoxWrapperClass).
        var found = new List<IntPtr>();
        var details = new StringBuilder();
        foreach (var window in Windows(dialog)) {
            var windowClass = Class(window);
            var controlId = GetDlgCtrlID(window);
            var visible = IsWindowVisible(window);
            var enabled = IsWindowEnabled(window);
            var parent = GetParent(window);
            var parentClass = parent != IntPtr.Zero ? Class(parent) : "";
            var parentId = parent != IntPtr.Zero ? GetDlgCtrlID(parent) : 0;
            details.AppendFormat("id={0},class={1},parent={2}/{3},vis={4},en={5}; ",
                                 controlId, windowClass, parentId, parentClass, visible, enabled);
            if (windowClass != "Edit" || !visible || !enabled) continue;
            if (HasAncestorClass(window, dialog, "ReBarWindow32")
                || HasAncestorClass(window, dialog, "UniversalSearchBand")
                || HasAncestorClass(window, dialog, "SearchEditBoxWrapperClass")
                || HasAncestorClass(window, dialog, "Address Band Root")) {
                continue;
            }
            bool isFilenameCombo = parentClass == "ComboBox"
                && (HasAncestorClass(window, dialog, "FloatNotifySink")
                    || HasAncestorClass(window, dialog, "DUIViewWndClassName"));
            if (controlId == 1152 || HasAncestorControlId(window, dialog, 1148) || isFilenameCombo) {
                found.Add(window);
            }
        }
        if (found.Count != 1) {
            throw new InvalidOperationException("No unique owned filename Edit (" + found.Count + "): " + details);
        }
        return found[0];
    }

    private static bool Open(IntPtr dialog) {
        return IsWindow(dialog) && IsWindowVisible(dialog);
    }

    private static bool Click(IntPtr dialog, int id) {
        var button = Control(dialog, id, "Button");
        if (!IsWindowEnabled(button)) return false;
        // BM_CLICK operates the native button once. Enter must not leak into
        // the application's Add modal after the system dialog has closed.
        if (!PostMessage(button, 0x00F5, IntPtr.Zero, IntPtr.Zero)) {
            throw new InvalidOperationException("Chooser button could not receive BM_CLICK: " + id);
        }
        Console.Error.WriteLine("Chooser button {0}: {1}", id, Text(button));
        return true;
    }

    private static string ReadEditText(IntPtr edit) {
        // GetWindowText cannot read another process's Edit contents. WM_GETTEXT
        // is marshalled by Windows and observes the actual native field value.
        var value = new StringBuilder(32768);
        UIntPtr result;
        return ReadTextMessage(edit, 0x000D, new UIntPtr((uint)value.Capacity), value, 2, 1000, out result) == IntPtr.Zero
            ? null : value.ToString();
    }

    private static void CheckReceiver(IntPtr dialog, IntPtr edit, uint expectedPid) {
        var deadline = DateTime.UtcNow.AddSeconds(5);
        bool waiting = false;
        do {
            uint dialogPid, editPid;
            GetWindowThreadProcessId(dialog, out dialogPid);
            GetWindowThreadProcessId(edit, out editPid);
            bool open = Open(dialog), exists = IsWindow(edit), child = IsChild(dialog, edit);
            string controlClass = Class(edit);
            if (!open || !exists || dialogPid != expectedPid || editPid != expectedPid || !child || controlClass != "Edit") {
                throw new InvalidOperationException(String.Format(
                    "Native chooser lost its owned filename control: open={0}, exists={1}, child={2}, class={3}, dialogPid={4}, editPid={5}, expectedPid={6}",
                    open, exists, child, controlClass, dialogPid, editPid, expectedPid));
            }
            if (IsWindowVisible(edit) && IsWindowEnabled(edit)) return;
            // Autocomplete can temporarily disable or hide the same Edit.
            // Wait only on this verified receiver; never reacquire or replay.
            if (!waiting) Console.Error.WriteLine("Waiting for the same owned filename control to become visible and enabled");
            waiting = true;
            Thread.Sleep(10);
        } while (DateTime.UtcNow < deadline);
        throw new InvalidOperationException("Native chooser filename control stayed unavailable for 5 seconds");
    }

    private static void WaitForText(IntPtr dialog, IntPtr edit, uint pid, string expected) {
        var deadline = DateTime.UtcNow.AddSeconds(5);
        string actual;
        do {
            CheckReceiver(dialog, edit, pid);
            // The shell can briefly stop processing messages while populating
            // autocomplete. Poll only the field value; never resend input.
            actual = ReadEditText(edit);
            if (actual == expected) return;
            Thread.Sleep(10);
        } while (DateTime.UtcNow < deadline);
        // Never replay an unacknowledged keystroke: a delayed character could
        // otherwise be duplicated, or input could reach another application.
        throw new InvalidOperationException("Chooser did not acknowledge path input. Expected: " + expected
            + "; actual: " + (actual ?? "<WM_GETTEXT timeout>"));
    }

    private static void EnterPath(IntPtr dialog, IntPtr edit, string path) {
        uint pid;
        GetWindowThreadProcessId(dialog, out pid);
        CheckReceiver(dialog, edit, pid);
        TypePath(dialog, edit, pid, path);
    }

    private static void TypePath(IntPtr dialog, IntPtr edit, uint pid, string path) {
        // Send native character events to the verified owned Edit. WM_SETTEXT
        // only changes its appearance; WM_CHAR also updates IFileDialog's
        // internal selection. Do not route text through a global keyboard
        // queue, where the shell's autocomplete can discard queued keys.
        UIntPtr selectResult;
        if (SendControlMessage(edit, 0x00B1, UIntPtr.Zero, new IntPtr(-1), 2, 1000, out selectResult) == IntPtr.Zero) {
            throw new InvalidOperationException("Native chooser could not select the filename");
        }
        if (!PostMessage(edit, 0x0102, new IntPtr(0x08), new IntPtr(1))) {
            throw new InvalidOperationException("Native chooser could not clear the filename");
        }
        WaitForText(dialog, edit, pid, "");
        var expected = new StringBuilder();
        foreach (char character in path) {
            CheckReceiver(dialog, edit, pid);
            if (!PostMessage(edit, 0x0102, new IntPtr(character), new IntPtr(1))) {
                throw new InvalidOperationException("Native chooser could not receive a character event");
            }
            // Read back each character before sending another. Never click
            // Save when the actual field does not match the complete path.
            expected.Append(character);
            WaitForText(dialog, edit, pid, expected.ToString());
        }
        WaitForText(dialog, edit, pid, path);
        Console.Error.WriteLine("Native folder field input: {0}", path);
    }

    public static Dictionary<string, object> Run(string application, string title, string action, string path) {
        application = Path.GetFullPath(application);
        var dialog = FindOwnedDialog(application, title);
        int pid = ProcessId(dialog);
        Console.Error.WriteLine("Owned chooser HWND={0}, pid={1}, title={2}", dialog, pid, Text(dialog));
        if (action == "cancel") {
            if (!String.IsNullOrEmpty(path)) EnterPath(dialog, FilenameControl(dialog), path);
            if (!Click(dialog, 2)) throw new InvalidOperationException("Chooser Cancel is disabled");
        } else if (action == "choose") {
            // 1152 is the folder field; the last UIA Edit is the Search box.
            var edit = FilenameControl(dialog);
            EnterPath(dialog, edit, path);
            var deadline = DateTime.UtcNow.AddSeconds(10);
            bool invoked = false;
            do {
                if (!Open(dialog)) throw new InvalidOperationException("Chooser closed before accepting the path");
                invoked = Click(dialog, 1);
                if (invoked) break;
                Thread.Sleep(100);
            } while (DateTime.UtcNow < deadline);
            if (!invoked) throw new InvalidOperationException("Chooser Open is disabled");
        } else {
            throw new ArgumentException("Unknown chooser action: " + action);
        }
        var closedDeadline = DateTime.UtcNow.AddSeconds(10);
        while (Open(dialog) && DateTime.UtcNow < closedDeadline) Thread.Sleep(100);
        if (Open(dialog)) throw new InvalidOperationException("Folder chooser did not close");
        return new Dictionary<string, object> {
            { "transport", "Windows Common Item Dialog controls" },
            { "window", dialog.ToInt64() }, { "pid", pid }, { "application", application }
        };
    }
}
"@
# Keep primitive Win32 calls inside typed C#. PowerShell's dynamic pipeline
# binder otherwise rejects native Int32 return values on the hosted desktop.
[QaFolderDialog]::Run($env:QA_PICKER_APPLICATION, $env:QA_PICKER_TITLE, $env:QA_PICKER_ACTION, $env:QA_PICKER_PATH) |
    ConvertTo-Json -Depth 4 -Compress
